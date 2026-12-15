use crate::Error;
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use sqlx::PgPool;
use sha2::{Digest,Sha256};

pub struct Credential { pub value: Zeroizing<Vec<u8>>, pub revision: [u8;32] }
use std::time::Duration;
use zeroize::Zeroizing;

// JSON array encoding unambiguously separates issuer, subject and integration.
// OpenBao derived transit key makes ciphertext copied to another context unusable.
fn context(issuer: &str, subject: &str, integration: &str) -> String {
    STANDARD.encode(json!(["mcp-credential-v1", issuer, subject, integration]).to_string())
}

pub struct Vault {
    db: PgPool,
    client: Client,
    encrypt_url: Url,
    decrypt_url: Url,
    token: Zeroizing<String>,
}

impl Vault {
    pub fn new(db: PgPool, client: Client, base: Url, token: Zeroizing<String>) -> Result<Self, Error> {
        if base.path() != "/" { return Err("BAO_URL must not include a path".into()); }
        Ok(Self {
            db, client, token,
            encrypt_url: base.join("/v1/transit/encrypt/mcp-credentials")?,
            decrypt_url: base.join("/v1/transit/decrypt/mcp-credentials")?,
        })
    }

    async fn transit(&self, url: &Url, body: &Value, field: &str) -> Result<Zeroizing<String>, ()> {
        let current = if let Ok(path) = std::env::var("BAO_TOKEN_FILE") {
            Zeroizing::new(std::fs::read_to_string(path).map_err(|_| ())?.trim_end_matches(['\r','\n']).to_owned())
        } else { self.token.clone() };
        let mut token = reqwest::header::HeaderValue::from_str(current.as_str()).map_err(|_| ())?;
        token.set_sensitive(true);
        let response = self.client.post(url.clone()).header("X-Vault-Token", token)
            .json(body).timeout(Duration::from_secs(8)).send().await.map_err(|_| ())?;
        if !response.status().is_success() { return Err(()); }
        let data = response.json::<Value>().await.map_err(|_| ())?;
        Ok(Zeroizing::new(data.get("data").and_then(|d| d.get(field))
            .and_then(Value::as_str).ok_or(())?.to_owned()))
    }

    pub async fn put(&self, issuer: &str, sub: &str, id: &str, value: &[u8]) -> Result<(), ()> {
        let ciphertext = self.transit(&self.encrypt_url, &json!({
            "plaintext": STANDARD.encode(value), "context": context(issuer, sub, id)
        }), "ciphertext").await?;
        if !ciphertext.starts_with("vault:v") { return Err(()); }
        sqlx::query("INSERT INTO credentials (issuer, subject, integration, ciphertext) VALUES ($1,$2,$3,$4)
            ON CONFLICT (issuer,subject,integration) DO UPDATE SET ciphertext=EXCLUDED.ciphertext, updated_at=now()")
            .bind(issuer).bind(sub).bind(id).bind(ciphertext.as_str()).execute(&self.db).await.map_err(|_| ())?;
        Ok(())
    }

    pub async fn get(&self, issuer: &str, sub: &str, id: &str) -> Result<Option<Credential>, ()> {
        let ciphertext: Option<String> = sqlx::query_scalar(
            "SELECT ciphertext FROM credentials WHERE issuer=$1 AND subject=$2 AND integration=$3")
            .bind(issuer).bind(sub).bind(id).fetch_optional(&self.db).await.map_err(|_| ())?;
        let Some(ciphertext) = ciphertext else { return Ok(None); };
        let revision = Sha256::digest(ciphertext.as_bytes()).into();
        let plain = self.transit(&self.decrypt_url, &json!({
            "ciphertext": ciphertext, "context": context(issuer, sub, id)
        }), "plaintext").await?;
        let bytes = STANDARD.decode(plain.as_bytes()).map_err(|_| ())?;
        Ok(Some(Credential { value: Zeroizing::new(bytes), revision }))
    }

    pub async fn exists(&self, issuer: &str, sub: &str, id: &str) -> Result<bool, ()> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM credentials WHERE issuer=$1 AND subject=$2 AND integration=$3)")
            .bind(issuer).bind(sub).bind(id).fetch_one(&self.db).await.map_err(|_| ())
    }

    pub async fn delete(&self, issuer: &str, sub: &str, id: &str) -> Result<(), ()> {
        sqlx::query("DELETE FROM credentials WHERE issuer=$1 AND subject=$2 AND integration=$3")
            .bind(issuer).bind(sub).bind(id).execute(&self.db).await.map_err(|_| ())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_isolated_by_issuer_subject_and_integration() {
        let a = context("issuer", "alice", "clockify");
        assert_ne!(a, context("issuer", "bob", "clockify"));
        assert_ne!(a, context("other", "alice", "clockify"));
        assert_ne!(a, context("issuer", "alice", "github"));
        assert_ne!(context("a", "bc", "d"), context("ab", "c", "d"));
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;

    // Run only against the disposable test database and OpenBao instance from CI.
    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL and OpenBao"]
    async fn two_user_credential_isolation() {
        let db_url=std::env::var("CI_TEST_DATABASE_URL").expect("test database required");
        let bao_url=std::env::var("CI_TEST_BAO_URL").expect("test vault required");
        let token=std::env::var("CI_TEST_BAO_TOKEN").expect("test vault token required");
        let url=Url::parse(&bao_url).unwrap();
        assert_eq!(url.host_str(),Some("127.0.0.1"));
        assert!(db_url.contains("@127.0.0.1:"));
        let db=PgPoolOptions::new().max_connections(2).connect(&db_url).await.unwrap();
        let vault=Vault::new(db.clone(),Client::builder().no_proxy()
            .redirect(reqwest::redirect::Policy::none()).build().unwrap(),url,Zeroizing::new(token)).unwrap();
        let issuer="https://test-issuer.invalid";
        let a=b"fictional-alice-key";
        let b=b"fictional-bob-key";
        vault.put(issuer,"alice","clockify",a).await.unwrap();
        vault.put(issuer,"bob","clockify",b).await.unwrap();
        let alice=vault.get(issuer,"alice","clockify").await.unwrap().unwrap();
        let bob=vault.get(issuer,"bob","clockify").await.unwrap().unwrap();
        assert_eq!(alice.value.as_slice(),a);
        assert_eq!(bob.value.as_slice(),b);
        assert_ne!(alice.revision,bob.revision);
        assert!(vault.get(issuer,"alice","other").await.unwrap().is_none());
        assert!(vault.get("other","alice","clockify").await.unwrap().is_none());
        assert!(vault.exists(issuer,"alice","clockify").await.unwrap());
        let ciphertext:String=sqlx::query_scalar("SELECT ciphertext FROM credentials WHERE issuer=$1 AND subject=$2 AND integration=$3")
            .bind(issuer).bind("bob").bind("clockify").fetch_one(&db).await.unwrap();
        assert!(ciphertext.starts_with("vault:v"));
        assert!(!ciphertext.contains("fictional-bob-key"));
        sqlx::query("UPDATE credentials SET ciphertext=$1 WHERE issuer=$2 AND subject=$3 AND integration=$4")
            .bind(&ciphertext).bind(issuer).bind("alice").bind("clockify").execute(&db).await.unwrap();
        assert!(vault.get(issuer,"alice","clockify").await.is_err());
        assert_eq!(vault.get(issuer,"bob","clockify").await.unwrap().unwrap().value.as_slice(),b);
        vault.put(issuer,"alice","clockify",b"fictional-new-key").await.unwrap();
        let updated=vault.get(issuer,"alice","clockify").await.unwrap().unwrap();
        assert_ne!(updated.revision,alice.revision);
        assert_eq!(updated.value.as_slice(),b"fictional-new-key");
        vault.delete(issuer,"alice","clockify").await.unwrap();
        assert!(!vault.exists(issuer,"alice","clockify").await.unwrap());
        assert!(vault.get(issuer,"alice","clockify").await.unwrap().is_none());
        assert_eq!(vault.get(issuer,"bob","clockify").await.unwrap().unwrap().value.as_slice(),b);
        vault.delete(issuer,"bob","clockify").await.unwrap();
    }
}
