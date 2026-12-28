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
/// Left behind by "Sign out": the next sign-in must ask for the password.
const SIGNED_OUT: &str = "__Host-mcp_signed_out";
const SIGNED_OUT_TTL: u64 = 43200;
const CONNECT: &str = "__Host-mcp_connect";
const CONNECT_TTL: u64 = 900;
const CAPACITY: usize = 4096;
struct Entry { secret: Zeroizing<String>, profile: bool, until: Instant }
/// What the profile page shows. Keycloak owns these values and reads them on every introspection.
#[derive(Clone,Debug,Default,Deserialize,serde::Serialize)]
#[serde(default)]
pub struct Account { username: String, first_name: String, last_name: String, email: String, email_verified: bool, pending_email: String }
/// The refresh token is only used to end the Keycloak session on sign-out.
struct Session { access: Zeroizing<String>, refresh: Option<Zeroizing<String>>, until: Instant }
/// A ChatGPT authorization request parked while the wizard runs.
struct Connect { query: String, integration: &'static str, state: Option<String>, until: Instant }
#[derive(Default)]
struct Store { pending: HashMap<String,Entry>, sessions: HashMap<String,Session>, connects: HashMap<String,Connect> }
impl Store {
    fn prune(&mut self) {
        let now=Instant::now();
        self.pending.retain(|_,v|v.until>now);
        self.sessions.retain(|_,v|v.until>now);
        self.connects.retain(|_,v|v.until>now);
    }
}
pub struct Portal {
    authorization: Url, token: Url, end_session: Url, redirect: Url, origin: String,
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
        let mut end_session=token.clone();
        let path=token.path().strip_suffix("/token").map(|b|format!("{b}/logout")).ok_or("Invalid PORTAL_TOKEN_URL")?;
        end_session.set_path(&path);
        let client_id=required("PORTAL_CLIENT_ID")?;
        if client_id==cfg.client_id{return Err("Separate portal client required".into());}
        let mut scopes:Vec<_>=cfg.integrations.values().map(|i|i.credential_scope.as_str()).collect();
        scopes.sort_unstable();
        let dir=env::var("PORTAL_ASSETS_DIR").unwrap_or_else(|_|"portal/dist".into());
        let dir=std::path::Path::new(&dir);
        Ok(Some(Self{authorization,token,end_session,client_id,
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
        ("content-security-policy","default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self' https://chatgpt.com"),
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
    let mut s=p.store.lock().await;s.prune();s.sessions.get(&id).map(|v|v.access.clone())
}
fn now()->Option<u64>{SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d|d.as_secs())}
fn permitted(app:&App,c:&Claims,t:u64)->Vec<String>{
    let mut ids:Vec<_>=app.cfg.integrations.iter().filter(|(_,i)|super::subject_allowed(i.owner_subject.as_deref(), &c.sub) && validate_claims(c,app.cfg.issuer.as_str(),app.cfg.portal_resource.as_str(),&i.credential_scope,t)).map(|(id,_)|id.clone()).collect();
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
#[derive(Deserialize)]
pub struct LoginQuery{create:Option<String>,change:Option<String>,to:Option<String>}
pub async fn login(State(app):State<Arc<App>>,h:HeaderMap,Query(q):Query<LoginQuery>)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    let state=random();let verifier=Zeroizing::new(random());
    let mut url=p.authorization.clone();
    // Keycloak's registration entry point takes the same parameters as authorization.
    if q.create.as_deref()==Some("1"){
        if let Some(path)=url.path().strip_suffix("/auth").map(|b|format!("{b}/registrations")){url.set_path(&path);}
    }
    url.query_pairs_mut().append_pair("response_type","code").append_pair("client_id",&p.client_id)
        .append_pair("redirect_uri",p.redirect.as_str()).append_pair("scope",&p.scope)
        .append_pair("resource",app.cfg.portal_resource.as_str()).append_pair("state",&state)
        .append_pair("code_challenge",&challenge(verifier.as_str())).append_pair("code_challenge_method","S256");
    // Keycloak shows the form, asks to sign in again when that was too long ago, and confirms a new address by mail.
    let action=match q.change.as_deref(){None=>None,Some("name")=>Some("UPDATE_PROFILE"),Some("email")=>Some("UPDATE_EMAIL"),
        Some("password")=>Some("UPDATE_PASSWORD"),_=>return error(StatusCode::BAD_REQUEST)};
    if let Some(action)=action{url.query_pairs_mut().append_pair("kc_action",action);}
    let profile=action.is_some()||q.to.as_deref()==Some("profile");
    if h.get_all(header::COOKIE).iter().any(|v|v.to_str().is_ok_and(|v|v.contains(SIGNED_OUT)))&&q.create.is_none(){
        url.query_pairs_mut().append_pair("prompt","login");
    }
    {let mut s=p.store.lock().await;s.prune();
        if let Some(old)=cookie(&h,LOGIN){s.pending.remove(&old);}
        if s.pending.len()>=CAPACITY{return error(StatusCode::SERVICE_UNAVAILABLE);}
        s.pending.insert(state.clone(),Entry{secret:verifier,profile,until:Instant::now()+Duration::from_secs(300)});
    }
    let mut r=Redirect::to(url.as_str()).into_response();r.headers_mut().append(header::SET_COOKIE,set_cookie(LOGIN,&state,300));harden(r)
}
#[derive(Deserialize)]
pub struct Callback {state:Option<String>,code:Option<String>,error:Option<String>}
#[derive(Deserialize)]
struct TokenResponse{access_token:String,token_type:String,refresh_token:Option<String>}
pub async fn callback(State(app):State<Arc<App>>,h:HeaderMap,Query(q):Query<Callback>)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    // For example when the sign-in was finished in another tab. Nothing is signed in here: show the current state.
    if q.error.is_some(){return harden(Redirect::to("/oauth/continue").into_response());}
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
    let token=Zeroizing::new(result.access_token);let refresh=result.refresh_token.map(Zeroizing::new);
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
        s.sessions.insert(id.clone(),Session{access:token,refresh,until:Instant::now()+Duration::from_secs(ttl)});
    }
    let connecting=match cookie(&h,CONNECT){Some(c)=>p.store.lock().await.connects.contains_key(&c),None=>false};
    let mut r=Redirect::to(if pending.profile{"/account/profile"}else if connecting{"/oauth/continue"}else{"/account"}).into_response();
    r.headers_mut().append(header::SET_COOKIE,set_cookie(LOGIN,"",0));r.headers_mut().append(header::SET_COOKIE,set_cookie(SESSION,&id,ttl));
    r.headers_mut().append(header::SET_COOKIE,set_cookie(SIGNED_OUT,"",0));harden(r)
}
pub async fn session(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    if !protected(&p.origin,&h,&Method::GET){return error(StatusCode::FORBIDDEN);}
    let Some(token)=session_token(p,&h).await else{return error(StatusCode::UNAUTHORIZED);};
    let c=match introspect(&app,token.as_str()).await{Ok(c)=>c,Err(s)=>return error(s)};
    let Some(t)=now()else{return error(StatusCode::SERVICE_UNAVAILABLE);};
    let ids=permitted(&app,&c,t);if ids.is_empty(){return error(StatusCode::UNAUTHORIZED);}
    let items:Vec<_>=ids.iter().filter_map(|id|app.cfg.integrations.get(id).map(|i|json!({"id":id,"name":i.name,"url":i.resource.as_str(),"scope":i.scope}))).collect();
    harden(Json(json!({"integrations":items,"account":c.gateway_account.unwrap_or_default()})).into_response())
}
pub async fn logout(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    if !protected(&p.origin,&h,&Method::POST){return error(StatusCode::FORBIDDEN);}
    let session={let mut s=p.store.lock().await;if let Some(id)=cookie(&h,LOGIN){s.pending.remove(&id);}cookie(&h,SESSION).and_then(|id|s.sessions.remove(&id))};
    // Also end the Keycloak session, or the next sign-in would not ask for a password. Offline access of MCP clients stays.
    // When this fails or the portal session was already gone, the cookie below still forces a new sign-in.
    if let Some(refresh)=session.and_then(|s|s.refresh){
        let ended=app.client.post(p.end_session.clone()).basic_auth(&p.client_id,Some(p.client_secret.as_str()))
            .form(&[("refresh_token",refresh.as_str())]).timeout(Duration::from_secs(8)).send().await;
        if !ended.is_ok_and(|r|r.status().is_success()){eprintln!("portal sign-out: Keycloak session not ended");}
    }
    let mut r=StatusCode::NO_CONTENT.into_response();
    r.headers_mut().append(header::SET_COOKIE,set_cookie(SESSION,"",0));r.headers_mut().append(header::SET_COOKIE,set_cookie(LOGIN,"",0));
    r.headers_mut().append(header::SET_COOKIE,set_cookie(SIGNED_OUT,"1",SIGNED_OUT_TTL));harden(r)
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
// ---- ChatGPT connect wizard -------------------------------------------------
// ChatGPT's authorization request first lands here. The user signs in (or
// registers), must have a saved integration credential, and only then is the
// unchanged request forwarded to Keycloak for consent. Cancelling returns a
// standard access_denied to ChatGPT, so no unusable connector is created.

#[derive(Debug,PartialEq)]
struct ParsedAuthorize{client_id:String,state:Option<String>}
fn parse_authorize(query:&str)->Option<ParsedAuthorize>{
    if query.is_empty()||query.len()>4096{return None;}
    let (mut client,mut redirect,mut response,mut state)=(None,None,None,None);
    let parsed=Url::parse(&format!("https://request.invalid/?{query}")).ok()?;
    for (k,v) in parsed.query_pairs(){
        let slot=match k.as_ref(){"client_id"=>&mut client,"redirect_uri"=>&mut redirect,"response_type"=>&mut response,"state"=>&mut state,_=>continue};
        if slot.is_some(){return None;}
        *slot=Some(v.into_owned());
    }
    if redirect.as_deref()!=Some(client_registration::CALLBACK)||response.as_deref()!=Some("code"){return None;}
    if state.as_ref().is_some_and(|s|s.len()>1024){return None;}
    Some(ParsedAuthorize{client_id:client?,state})
}
fn plain(status:StatusCode,text:&'static str)->Response{
    harden((status,[(header::CONTENT_TYPE,"text/plain; charset=utf-8")],text).into_response())
}
fn clear_connect(mut r:Response)->Response{r.headers_mut().append(header::SET_COOKIE,set_cookie(CONNECT,"",0));r}
/// Signed-in subject of the portal session, if any.
async fn portal_subject(app:&App,p:&Portal,h:&HeaderMap)->Result<Option<String>,StatusCode>{
    let Some(token)=session_token(p,h).await else{return Ok(None);};
    let c=introspect(app,token.as_str()).await?;
    let t=now().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    Ok((!permitted(app,&c,t).is_empty()).then_some(c.sub))
}
/// Decide the next wizard step for a parked request.
async fn next_step(app:&App,p:&Portal,h:&HeaderMap,id:&str)->Response{
    let parked={let mut s=p.store.lock().await;s.prune();s.connects.get(id).map(|c|(c.query.clone(),c.integration))};
    let Some((query,integration))=parked else{return clear_connect(harden(Redirect::to("/account").into_response()));};
    let sub=match portal_subject(app,p,h).await{Ok(s)=>s,Err(s)=>return error(s)};
    let Some(sub)=sub else{return harden(Redirect::to("/account/connect").into_response());};
    if !app.cfg.integrations.get(integration).is_some_and(|i|super::subject_allowed(i.owner_subject.as_deref(), &sub)){return error(StatusCode::FORBIDDEN);}
    match app.vault.exists(app.cfg.issuer.as_str(),&sub,integration).await{
        Ok(true)=>{
            p.store.lock().await.connects.remove(id);
            let mut url=p.authorization.clone();url.set_query(Some(&query));
            clear_connect(harden(Redirect::to(url.as_str()).into_response()))
        },
        Ok(false)=>harden(Redirect::to("/account/connect").into_response()),
        Err(_)=>error(StatusCode::SERVICE_UNAVAILABLE),
    }
}
pub async fn authorize(State(app):State<Arc<App>>,h:HeaderMap,uri:axum::http::Uri)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    let query=uri.query().unwrap_or("");
    let parsed=parse_authorize(query);
    let integration=parsed.as_ref().and_then(|a|client_registration::integration_for(&app,&a.client_id));
    let (Some(parsed),Some(integration))=(parsed,integration)else{
        return plain(StatusCode::BAD_REQUEST,"Invalid connection request. Start again from ChatGPT.");
    };
    let id=random();
    {let mut s=p.store.lock().await;s.prune();
        if let Some(old)=cookie(&h,CONNECT){s.connects.remove(&old);}
        if s.connects.len()>=CAPACITY{return error(StatusCode::SERVICE_UNAVAILABLE);}
        s.connects.insert(id.clone(),Connect{query:query.to_owned(),integration,state:parsed.state,until:Instant::now()+Duration::from_secs(CONNECT_TTL)});
    }
    let mut r=next_step(&app,p,&h,&id).await;
    if !r.headers().get_all(header::SET_COOKIE).iter().any(|v|v.to_str().is_ok_and(|v|v.starts_with(&format!("{CONNECT}=;")))){
        r.headers_mut().append(header::SET_COOKIE,set_cookie(CONNECT,&id,CONNECT_TTL));
    }
    r
}
pub async fn resume(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    let Some(id)=cookie(&h,CONNECT)else{return harden(Redirect::to("/account").into_response());};
    next_step(&app,p,&h,&id).await
}
pub async fn cancel(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    // Plain HTML form post from the wizard page: require our exact Origin.
    let mut origins=h.get_all(header::ORIGIN).iter();
    if origins.next().and_then(|v|v.to_str().ok())!=Some(p.origin.as_str())||origins.next().is_some(){return error(StatusCode::FORBIDDEN);}
    let parked=match cookie(&h,CONNECT){Some(id)=>p.store.lock().await.connects.remove(&id),None=>None};
    let Some(parked)=parked else{return clear_connect(harden(Redirect::to("/account").into_response()));};
    let Ok(mut url)=Url::parse(client_registration::CALLBACK)else{return error(StatusCode::INTERNAL_SERVER_ERROR);};
    {let mut q=url.query_pairs_mut();
        q.append_pair("error","access_denied")
         .append_pair("error_description","Connection cancelled: a saved integration API key is required. Add it at /account and connect again.");
        if let Some(state)=&parked.state{q.append_pair("state",state);}
        q.append_pair("iss",app.cfg.issuer.as_str());}
    clear_connect(harden(Redirect::to(url.as_str()).into_response()))
}
pub async fn connect_state(State(app):State<Arc<App>>,h:HeaderMap)->Response{
    let Some(p)=&app.portal else{return error(StatusCode::NOT_FOUND);};
    if !protected(&p.origin,&h,&Method::GET){return error(StatusCode::FORBIDDEN);}
    let integration=match cookie(&h,CONNECT){Some(id)=>{let mut s=p.store.lock().await;s.prune();s.connects.get(&id).map(|c|c.integration)},None=>None};
    let Some(integration)=integration else{return error(StatusCode::NOT_FOUND);};
    let Some(i)=app.cfg.integrations.get(integration)else{return error(StatusCode::NOT_FOUND);};
    let sub=match portal_subject(&app,p,&h).await{Ok(s)=>s,Err(s)=>return error(s)};
    if sub.as_ref().is_some_and(|sub|!super::subject_allowed(i.owner_subject.as_deref(), sub)){return error(StatusCode::FORBIDDEN);}
    let saved=match &sub{Some(sub)=>match app.vault.exists(app.cfg.issuer.as_str(),sub,integration).await{Ok(v)=>v,Err(_)=>return error(StatusCode::SERVICE_UNAVAILABLE)},None=>false};
    harden(Json(json!({"integration":{"id":integration,"name":i.name},"signed_in":sub.is_some(),"saved":saved})).into_response())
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
    #[test]fn authorize_request_is_bounded_to_the_chatgpt_callback(){
        let mut u=Url::parse("https://x.invalid/").unwrap();u.query_pairs_mut().append_pair("cb",client_registration::CALLBACK);
        let cb=u.query().unwrap().trim_start_matches("cb=").to_owned();
        let ok=format!("response_type=code&client_id=clockify-chatgpt&redirect_uri={cb}&state=abc&scope=openid");
        assert_eq!(parse_authorize(&ok),Some(ParsedAuthorize{client_id:"clockify-chatgpt".into(),state:Some("abc".into())}));
        assert!(parse_authorize(&ok.replace(&cb,"https%3A%2F%2Fevil.example%2Fcb")).is_none());
        assert!(parse_authorize(&format!("{ok}&client_id=other")).is_none());
        assert!(parse_authorize(&ok.replace("response_type=code","response_type=token")).is_none());
        assert!(parse_authorize(&format!("{ok}&x={}","a".repeat(5000))).is_none());
        assert!(parse_authorize("").is_none());
    }
    #[test]fn expiry(){let mut s=Store::default();s.sessions.insert("old".into(),Session{access:Zeroizing::new("x".into()),refresh:None,until:Instant::now()});s.prune();assert!(s.sessions.is_empty());}
}
