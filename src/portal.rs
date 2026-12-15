//! Same-origin BFF: OAuth access tokens stay on the server.
use super::*;
use axum::{extract::Query, response::Redirect};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};
use std::time::Instant;
use tokio::sync::Mutex;

const LOGIN: &str = "__Host-mcp_login";
const SESSION: &str = "__Host-mcp_session";
const CAPACITY: usize = 4096;
struct Entry { secret: Zeroizing<String>, until: Instant }
#[derive(Default)]
struct Store { pending: HashMap<String,Entry>, sessions: HashMap<String,Entry> }
impl Store {
    fn prune(&mut self) {
        let now=Instant::now();
        self.pending.retain(|_,v|v.until>now);
        self.sessions.retain(|_,v|v.until>now);
    }
}
pub struct Portal {
    authorization: Url, token: Url, redirect: Url, origin: String,
    client_id: String, client_secret: Zeroizing<String>, scope: String,
    index: Vec<u8>, js: Vec<u8>, css: Vec<u8>, store: Mutex<Store>,
}
impl Portal {
    pub fn load(cfg:&Config)->Result<Option<Self>,Error>{
        match env::var("PORTAL_ENABLED").as_deref(){
            Ok("true")=>{}, Ok("false")|Err(_)=>return Ok(None),
            _=>return Err("Invalid PORTAL_ENABLED".into()),
        }
        let authorization=https_url("PORTAL_AUTHORIZATION_URL")?;
        let token=identity_endpoint("PORTAL_TOKEN_URL",&cfg.issuer,cfg.bundled,"/auth/realms/mcp/protocol/openid-connect/token")?;
        if authorization.origin()!=cfg.issuer.origin() || (!cfg.bundled && token.origin()!=cfg.issuer.origin()){
            return Err("Portal OAuth URLs must share issuer origin".into());
        }
        let client_id=required("PORTAL_CLIENT_ID")?;
        if client_id==cfg.client_id{return Err("Separate portal client required".into());}
        let mut scopes:Vec<_>=cfg.integrations.values().map(|i|i.credential_scope.as_str()).collect();
        scopes.sort_unstable();
        let dir=env::var("PORTAL_ASSETS_DIR").unwrap_or_else(|_|"portal/dist".into());
        let dir=std::path::Path::new(&dir);
        Ok(Some(Self{authorization,token,client_id,
            redirect:cfg.public_base.join("/account/callback")?,
            origin:cfg.public_base.origin().ascii_serialization(),
            client_secret:secret("PORTAL_CLIENT_SECRET")?,scope:format!("openid {}",scopes.join(" ")),
            index:fs::read(dir.join("index.html"))?,js:fs::read(dir.join("app.js"))?,
            css:fs::read(dir.join("app.css"))?,store:Mutex::new(Store::default())}))
    }
}
fn random()->String {let mut b=[0u8;32];OsRng.fill_bytes(&mut b);URL_SAFE_NO_PAD.encode(b)}
fn challenge(v:&str)->String{URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes()))}
fn valid_id(v:&str)->bool{v.len()==43&&v.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
fn cookie(h:&HeaderMap,name:&str)->Option<String>{
    let mut result=None;
    for v in h.get_all(header::COOKIE).iter(){
        for p in v.to_str().ok()?.split(';'){
            if let Some((k,v))=p.trim().split_once('='){
                if k==name{if result.is_some()||!valid_id(v){return None;}result=Some(v.to_owned());}
            }
        }
    }
    result
}
fn set_cookie(n:&str,v:&str,ttl:u64)->HeaderValue{
    HeaderValue::from_str(&format!("{n}={v}; Path=/; Max-Age={ttl}; Secure; HttpOnly; SameSite=Lax")).expect("generated cookie")
}
fn harden(mut r:Response)->Response{
    let h=r.headers_mut();
    for (n,v) in [
        ("cache-control","no-store"),
        ("content-security-policy","default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'"),
        ("referrer-policy","no-referrer"),("x-content-type-options","nosniff"),("x-frame-options","DENY")
    ]{h.insert(n,HeaderValue::from_static(v));}
    r
}
fn error(s:StatusCode)->Response{harden(s.into_response())}
fn protected(origin:&str,h:&HeaderMap,m:&Method)->bool{
    let mut marker=h.get_all("x-portal-request").iter();
    if marker.next().and_then(|v|v.to_str().ok())!=Some("1")||marker.next().is_some(){return false;}
    let mut origins=h.get_all(header::ORIGIN).iter();
    match origins.next(){Some(v)=>origins.next().is_none()&&v.to_str().ok()==Some(origin),None=>*m==Method::GET}
}
async fn session_token(p:&Portal,h:&HeaderMap)->Option<Zeroizing<String>>{
    let id=cookie(h,SESSION)?;
    let mut s=p.store.lock().await;s.prune();s.sessions.get(&id).map(|v|v.secret.clone())
}
fn now()->Option<u64>{SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d|d.as_secs())}
fn permitted(app:&App,c:&Claims,t:u64)->Vec<String>{
    let mut ids:Vec<_>=app.cfg.integrations.iter().filter(|(_,i)|validate_claims(c,app.cfg.issuer.as_str(),app.cfg.portal_resource.as_str(),&i.credential_scope,t)).map(|(id,_)|id.clone()).collect();
    ids.sort_unstable();ids
}
pub async fn index(State(app):State<Arc<App>>)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    let mut response = harden(([(header::CONTENT_TYPE,"text/html; charset=utf-8")],p.index.clone()).into_response());
    // no-referrer on the document can turn the Origin of same-origin writes into "null".
    // Retain no-referrer on OAuth callback/redirect responses, not on the portal document.
    response.headers_mut().insert("referrer-policy", HeaderValue::from_static("same-origin"));
    response
}
pub async fn asset(State(app):State<Arc<App>>,Path(a):Path<String>)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    let (mime,data)=match a.as_str(){"app.js"=>("text/javascript; charset=utf-8",&p.js),"app.css"=>("text/css; charset=utf-8",&p.css),_=>return error(StatusCode::NOT_FOUND)};
    harden(([(header::CONTENT_TYPE,mime)],data.clone()).into_response())
}
pub async fn login(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    let state=random();let verifier=Zeroizing::new(random());
    let mut url=p.authorization.clone();
    url.query_pairs_mut().append_pair("response_type","code").append_pair("client_id",&p.client_id)
        .append_pair("redirect_uri",p.redirect.as_str()).append_pair("scope",&p.scope)
        .append_pair("resource",app.cfg.portal_resource.as_str()).append_pair("state",&state)
        .append_pair("code_challenge",&challenge(verifier.as_str())).append_pair("code_challenge_method","S256");
    {let mut s=p.store.lock().await;s.prune();
        if let Some(old)=cookie(&h,LOGIN){s.pending.remove(&old);}
        if s.pending.len()>=CAPACITY{return error(StatusCode::SERVICE_UNAVAILABLE);}
        s.pending.insert(state.clone(),Entry{secret:verifier,until:Instant::now()+Duration::from_secs(300)});
    }
    let mut r=Redirect::to(url.as_str()).into_response();r.headers_mut().append(header::SET_COOKIE,set_cookie(LOGIN,&state,300));harden(r)
}
#[derive(Deserialize)]
pub struct Callback {state:Option<String>,code:Option<String>}
#[derive(Deserialize)]
struct TokenResponse{access_token:String,token_type:String}
pub async fn callback(State(app):State<Arc<App>>,h:HeaderMap,Query(q):Query<Callback>)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    let (Some(state),Some(code))=(q.state,q.code)else{return error(StatusCode::BAD_REQUEST);};
    if cookie(&h,LOGIN).as_deref()!=Some(state.as_str())||code.is_empty()||code.len()>8192{return error(StatusCode::BAD_REQUEST);}
    let pending={let mut s=p.store.lock().await;s.prune();s.pending.remove(&state)};
    let Some(pending)=pending else{return error(StatusCode::BAD_REQUEST);};
    let result=app.client.post(p.token.clone()).basic_auth(&p.client_id,Some(p.client_secret.as_str()))
        .form(&[("grant_type","authorization_code"),("code",code.as_str()),("redirect_uri",p.redirect.as_str()),
            ("code_verifier",pending.secret.as_str()),("resource",app.cfg.portal_resource.as_str())])
        .timeout(Duration::from_secs(8)).send().await;
    let Ok(result)=result else{return error(StatusCode::SERVICE_UNAVAILABLE);};
    if !result.status().is_success(){return error(StatusCode::UNAUTHORIZED);}
    let Ok(result)=result.json::<TokenResponse>().await else{return error(StatusCode::SERVICE_UNAVAILABLE);};
    let token=Zeroizing::new(result.access_token);
    if !result.token_type.eq_ignore_ascii_case("bearer")||token.is_empty()||token.len()>16384||!token.bytes().all(|b|b.is_ascii_graphic()){return error(StatusCode::UNAUTHORIZED);}
    let claims=match introspect(&app,token.as_str()).await{Ok(c)=>c,Err(s)=>return error(s)};
    let Some(t)=now()else{return error(StatusCode::SERVICE_UNAVAILABLE);};
    if permitted(&app,&claims,t).is_empty(){
        for i in app.cfg.integrations.values(){
            if let Some(reason)=claim_rejection(&claims,app.cfg.issuer.as_str(),app.cfg.portal_resource.as_str(),&i.credential_scope,t){
                eprintln!("portal callback rejected: {}",reason);
            }
        }
        return harden((StatusCode::FORBIDDEN,"Sign-in could not be completed. Return to /account and try again.").into_response());
    }
    let ttl=1800.min(claims.exp.saturating_sub(t));let id=random();
    {let mut s=p.store.lock().await;s.prune();
        if let Some(old)=cookie(&h,SESSION){s.sessions.remove(&old);}
        if s.sessions.len()>=CAPACITY{return error(StatusCode::SERVICE_UNAVAILABLE);}
        s.sessions.insert(id.clone(),Entry{secret:token,until:Instant::now()+Duration::from_secs(ttl)});
    }
    let mut r=Redirect::to("/account").into_response();
    r.headers_mut().append(header::SET_COOKIE,set_cookie(LOGIN,"",0));r.headers_mut().append(header::SET_COOKIE,set_cookie(SESSION,&id,ttl));harden(r)
}
pub async fn session(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    if !protected(&p.origin,&h,&Method::GET){return error(StatusCode::FORBIDDEN);}
    let Some(token)=session_token(p,&h).await else{return error(StatusCode::UNAUTHORIZED);};
    let c=match introspect(&app,token.as_str()).await{Ok(c)=>c,Err(s)=>return error(s)};
    let Some(t)=now()else{return error(StatusCode::SERVICE_UNAVAILABLE);};
    let ids=permitted(&app,&c,t);if ids.is_empty(){return error(StatusCode::UNAUTHORIZED);}
    let items:Vec<_>=ids.iter().filter_map(|id|app.cfg.integrations.get(id).map(|i|json!({"id":id,"name":i.name,"url":i.resource.as_str(),"scope":i.scope}))).collect();
    harden(Json(json!({"integrations":items})).into_response())
}
pub async fn logout(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    if !protected(&p.origin,&h,&Method::POST){return error(StatusCode::FORBIDDEN);}
    {let mut s=p.store.lock().await;if let Some(id)=cookie(&h,SESSION){s.sessions.remove(&id);}if let Some(id)=cookie(&h,LOGIN){s.pending.remove(&id);}}
    let mut r=StatusCode::NO_CONTENT.into_response();
    r.headers_mut().append(header::SET_COOKIE,set_cookie(SESSION,"",0));r.headers_mut().append(header::SET_COOKIE,set_cookie(LOGIN,"",0));harden(r)
}
pub async fn credential(State(app):State<Arc<App>>,Path(id):Path<String>,mut req:Request)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    if !matches!(*req.method(),Method::GET|Method::PUT|Method::DELETE){return error(StatusCode::METHOD_NOT_ALLOWED);}
    if !protected(&p.origin,req.headers(),req.method()){return error(StatusCode::FORBIDDEN);}
    let Some(token)=session_token(p,req.headers()).await else{return error(StatusCode::UNAUTHORIZED);};
    let Ok(mut auth)=HeaderValue::from_str(&format!("Bearer {}",token.as_str()))else{return error(StatusCode::UNAUTHORIZED);};
    auth.set_sensitive(true);
    req.headers_mut().remove(header::ORIGIN);req.headers_mut().remove(header::COOKIE);
    req.headers_mut().insert(header::AUTHORIZATION,auth);
    harden(super::credentials(State(app),Path(id),req).await)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn pkce_vector(){assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),"E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");}
    #[test]fn cookie_and_csrf(){
        let id=random();let mut h=HeaderMap::new();h.insert(header::COOKIE,HeaderValue::from_str(&format!("{SESSION}={id}")).unwrap());
        assert_eq!(cookie(&h,SESSION),Some(id.clone()));
        h.append(header::COOKIE,HeaderValue::from_str(&format!("{SESSION}={id}")).unwrap());assert!(cookie(&h,SESSION).is_none());
        assert!(!protected("https://mcp.example",&h,&Method::GET));
        h.insert("x-portal-request",HeaderValue::from_static("1"));
        assert!(protected("https://mcp.example",&h,&Method::GET));assert!(!protected("https://mcp.example",&h,&Method::PUT));
        h.insert(header::ORIGIN,HeaderValue::from_static("null"));assert!(!protected("https://mcp.example",&h,&Method::PUT));
        h.insert(header::ORIGIN,HeaderValue::from_static("https://evil.example"));assert!(!protected("https://mcp.example",&h,&Method::PUT));
        h.insert(header::ORIGIN,HeaderValue::from_static("https://mcp.example"));assert!(protected("https://mcp.example",&h,&Method::PUT));
    }
    #[test]fn expiry(){let mut s=Store::default();s.sessions.insert("old".into(),Entry{secret:Zeroizing::new("x".into()),until:Instant::now()});s.prune();assert!(s.sessions.is_empty());}
}
