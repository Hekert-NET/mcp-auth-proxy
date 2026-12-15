//! Legacy Streamable HTTP session translation. The upstream ID is never exposed.
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::{rngs::OsRng, RngCore};
use std::{collections::HashMap, sync::Mutex, time::{Duration, Instant}};

const MAX_SESSIONS: usize = 4096;
const MAX_PER_USER: usize = 16;
const TTL: Duration = Duration::from_secs(1800);
pub const HEADER: &str = "mcp-session-id";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub subject: String,
    pub integration: String,
    pub revision: [u8;32],
}
struct Entry { owner: Owner, upstream: HeaderValue, expires: Instant }
#[derive(Default)]
pub struct Sessions(Mutex<HashMap<String,Entry>>);

fn opaque_id() -> String {
    let mut b=[0u8;32]; OsRng.fill_bytes(&mut b); URL_SAFE_NO_PAD.encode(b)
}
fn valid_upstream(v:&HeaderValue)->bool {
    !v.as_bytes().is_empty() && v.as_bytes().len()<=512 && v.as_bytes().iter().all(|b|(0x21..=0x7e).contains(b))
}

pub fn read_id(h:&HeaderMap)->Result<Option<&HeaderValue>,StatusCode>{
    let mut values=h.get_all(HEADER).iter();
    let v=values.next();
    if values.next().is_some() || v.is_some_and(|v|!valid_upstream(v)){
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(v)
}

impl Sessions {
    pub fn resolve(&self,id:&str,owner:&Owner)->Result<HeaderValue,StatusCode>{
        let mut entries=self.0.lock().map_err(|_|StatusCode::SERVICE_UNAVAILABLE)?;
        entries.retain(|_,e|e.expires>Instant::now());
        let e=entries.get(id).ok_or(StatusCode::NOT_FOUND)?;
        if &e.owner!=owner {return Err(StatusCode::NOT_FOUND);}
        Ok(e.upstream.clone())
    }
    pub fn create(&self,owner:Owner,mut upstream:HeaderValue)->Result<HeaderValue,StatusCode>{
        if !valid_upstream(&upstream){return Err(StatusCode::BAD_GATEWAY);}
        let mut entries=self.0.lock().map_err(|_|StatusCode::SERVICE_UNAVAILABLE)?;
        entries.retain(|_,e|e.expires>Instant::now());
        // Refuse ambiguous upstream session identifiers within a given integration.
        if entries.values().any(|e|e.owner.integration==owner.integration && e.upstream==upstream){
            return Err(StatusCode::BAD_GATEWAY);
        }
        if entries.len()>=MAX_SESSIONS || entries.values().filter(|e|e.owner.subject==owner.subject).count()>=MAX_PER_USER{
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let mut id=opaque_id();
        while entries.contains_key(&id){id=opaque_id();}
        upstream.set_sensitive(true);
        entries.insert(id.clone(),Entry{owner,upstream,expires:Instant::now()+TTL});
        let mut public=HeaderValue::from_str(&id).map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?;
        public.set_sensitive(true);
        Ok(public)
    }
    pub fn remove(&self,id:&str,owner:&Owner){
        if let Ok(mut entries)=self.0.lock(){
            if entries.get(id).is_some_and(|e|&e.owner==owner){entries.remove(id);}
        }
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn owner(subject:&str,integration:&str,revision:u8)->Owner{
        Owner{subject:subject.into(),integration:integration.into(),revision:[revision;32]}
    }
    #[test]fn isolates_user_integration_and_credential_revision(){
        let store=Sessions::default();let a=owner("alice","clockify",1);
        let id=store.create(a.clone(),HeaderValue::from_static("upstream-private")).unwrap();
        let id=id.to_str().unwrap();
        assert_ne!(id,"upstream-private");
        assert_eq!(store.resolve(id,&a).unwrap(),"upstream-private");
        for wrong in [owner("bob","clockify",1),owner("alice","other",1),owner("alice","clockify",2)]{
            assert_eq!(store.resolve(id,&wrong).unwrap_err(),StatusCode::NOT_FOUND);
            store.remove(id,&wrong);
        }
        assert!(store.resolve(id,&a).is_ok());
        store.remove(id,&a);
        assert_eq!(store.resolve(id,&a).unwrap_err(),StatusCode::NOT_FOUND);
    }
    #[test]fn rejects_duplicate_upstream_ids_and_expired_sessions(){
        let store=Sessions::default();let a=owner("alice","clockify",1);
        let id=store.create(a.clone(),HeaderValue::from_static("private")).unwrap();
        assert_eq!(store.create(owner("bob","clockify",1),HeaderValue::from_static("private")).unwrap_err(),StatusCode::BAD_GATEWAY);
        store.0.lock().unwrap().get_mut(id.to_str().unwrap()).unwrap().expires=Instant::now();
        assert_eq!(store.resolve(id.to_str().unwrap(),&a).unwrap_err(),StatusCode::NOT_FOUND);
    }
    #[test]fn rejects_duplicate_session_headers(){
        let mut h=HeaderMap::new();h.append(HEADER,HeaderValue::from_static("one"));h.append(HEADER,HeaderValue::from_static("two"));
        assert_eq!(read_id(&h).unwrap_err(),StatusCode::BAD_REQUEST);
    }
}
