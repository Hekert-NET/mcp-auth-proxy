//! Native Clockify tools on the Clockify REST API.
//!
//! Ported from agentworker (`common/clockify.py`, `orchestrator/clockify_tools.py`):
//! fixed hosts, bounded answers, no redirects, no automatic retries of writes, and
//! provider error text is never passed through (only status and known field names).
pub mod mcp;
pub mod tools;
#[cfg(test)]
mod fake_tests;

use axum::http::HeaderValue;
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::{Europe::Amsterdam as ZONE, Tz};
use reqwest::{Client, Method, Url};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

pub const PAGE_SIZE: usize = 100;
pub const MAX_PAGES: usize = 20;
const MAX_BYTES: usize = 2_000_000;
const ERROR_BYTES: usize = 16_384;

/// Clockify API bases (global or regional), from the integration manifest.
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub api: Url,
    pub reports: Url,
}

/// Safe, user-facing message. Never contains provider text, URLs or keys.
#[derive(Debug)]
pub struct Fault {
    pub message: String,
    pub status: Option<u16>,
}
impl Fault {
    pub fn new(message: impl Into<String>) -> Self { Self { message: message.into(), status: None } }
}
pub type R<T> = Result<T, Fault>;
fn fail<T>(message: impl Into<String>) -> R<T> { Err(Fault::new(message)) }

fn provider_fault(status: u16, body: &[u8]) -> Fault {
    let cause = match status {
        400 | 422 => "Invoer geweigerd door Clockify",
        401 | 403 => "Geen toegang; controleer API-sleutel, werkruimte, rechten en abonnement",
        404 => "Niet gevonden in Clockify; controleer werkruimte, project en categorie",
        409 => "Conflict bij Clockify; controleer de bestaande registratie",
        415 => "Clockify accepteert het verzoekformaat niet",
        429 => "Clockify-limiet bereikt; probeer het later opnieuw",
        s if s >= 500 => "Storing bij Clockify",
        _ => "Clockify weigert het verzoek",
    };
    let mut fields = std::collections::BTreeSet::new();
    if matches!(status, 400 | 422) && body.len() <= ERROR_BYTES {
        let known = |k: &str| -> Option<&'static str> {
            Some(match k {
                "userId" | "user_id" => "gebruiker",
                "projectId" | "project_id" => "project",
                "categoryId" | "category_id" => "categorie",
                "date" => "datum",
                "amount" => "kilometers/bedrag",
                "quantity" => "kilometers",
                "total" => "totaalbedrag",
                "billable" => "declarabel",
                "notes" => "omschrijving",
                "taskId" | "task_id" => "taak",
                "file" => "bestand",
                "changeFields" | "change_fields" => "gewijzigde velden",
                _ => return None,
            })
        };
        if let Ok(Value::Object(b)) = serde_json::from_slice::<Value>(body) {
            match b.get("errors") {
                Some(Value::Object(e)) => fields.extend(e.keys().filter_map(|k| known(k))),
                Some(Value::Array(e)) => fields.extend(
                    e.iter().filter_map(|x| x.get("field").and_then(Value::as_str)).filter_map(known),
                ),
                _ => {}
            }
            if let Some(m) = b.get("message").and_then(Value::as_str) {
                for word in m.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                    if let Some(f) = known(word) { fields.insert(f); }
                }
            }
        }
    }
    let detail = if fields.is_empty() {
        "; nadere oorzaak onbekend".to_owned()
    } else {
        format!("; Clockify noemt veld(en): {}", fields.into_iter().collect::<Vec<_>>().join(", "))
    };
    Fault { message: format!("{cause} (HTTP {status}){detail}. Er wordt niet automatisch opnieuw geboekt."), status: Some(status) }
}

pub fn ident(value: &str) -> R<String> {
    if !value.is_empty() && value.len() <= 128
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        Ok(value.to_owned())
    } else {
        fail("Ongeldig Clockify-id.")
    }
}
pub fn ident_v(value: Option<&Value>) -> R<String> {
    ident(value.and_then(Value::as_str).unwrap_or(""))
}

pub enum Body {
    None,
    Json(Value),
    Form(Vec<(&'static str, String)>),
    /// Multipart text fields plus one PDF as the `file` part: (fields, file name, bytes).
    Upload(Vec<(&'static str, String)>, String, Vec<u8>),
}

/// Read a response body of at most `limit` bytes within `secs` seconds.
async fn read_limited(mut response: reqwest::Response, limit: usize, secs: u64) -> R<Vec<u8>> {
    let started = Instant::now();
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Fault::new("Bestand niet volledig ontvangen."))? {
        if data.len() + chunk.len() > limit { return fail("Bestand is te groot."); }
        if started.elapsed().as_secs() > secs { return fail("Bestand kwam te traag binnen."); }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

async fn request(http: &Client, key: &HeaderValue, method: Method, url: Url, query: &[(&str, String)], body: Body) -> R<Option<Value>> {
    let started = Instant::now();
    let mut req = http.request(method.clone(), url)
        .header("x-api-key", key.clone())
        .header("accept", "application/json")
        .timeout(std::time::Duration::from_secs(if matches!(body, Body::Upload(..)) { 60 } else { 15 }));
    if !query.is_empty() { req = req.query(query); }
    req = match body {
        Body::None => req,
        Body::Json(v) => req.json(&v),
        Body::Form(fields) => {
            let mut form = reqwest::multipart::Form::new();
            for (k, v) in fields { form = form.text(k, v); }
            req.multipart(form)
        }
        Body::Upload(fields, name, bytes) => {
            let mut form = reqwest::multipart::Form::new();
            for (k, v) in fields { form = form.text(k, v); }
            let part = reqwest::multipart::Part::bytes(bytes).file_name(name).mime_str("application/pdf")
                .map_err(|_| Fault::new("Bestand kon niet worden verstuurd."))?;
            req.multipart(form.part("file", part))
        }
    };
    let unreliable = || Fault::new("Geen betrouwbaar antwoord van Clockify. Controleer een boeking in Clockify vóór een nieuwe poging.");
    let mut response = req.send().await.map_err(|_| unreliable())?;
    let status = response.status();
    let limit = if status.is_success() { MAX_BYTES } else { ERROR_BYTES };
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unreliable())? {
        if data.len() + chunk.len() > limit || started.elapsed().as_secs() > 20 {
            if !status.is_success() { data.clear(); break; }
            return fail("Antwoord van Clockify te groot of te traag; verklein de selectie.");
        }
        data.extend_from_slice(&chunk);
    }
    if !status.is_success() { return Err(provider_fault(status.as_u16(), &data)); }
    if data.iter().all(u8::is_ascii_whitespace) {
        return if method == Method::DELETE { Ok(None) } else { fail("Onverwacht leeg antwoord van Clockify.") };
    }
    match serde_json::from_slice::<Value>(&data) {
        Ok(v @ (Value::Object(_) | Value::Array(_))) => Ok(Some(v)),
        _ => fail("Onverwacht antwoord van Clockify."),
    }
}

fn base_join(base: &Url, rest: &str) -> R<Url> {
    Url::parse(&format!("{}/{}", base.as_str().trim_end_matches('/'), rest)).map_err(|_| Fault::new("Ongeldig Clockify-pad."))
}

/// The signed-in user's Clockify connection, resolved per request.
pub struct Clockify<'a> {
    http: &'a Client,
    key: &'a HeaderValue,
    ep: &'a Endpoints,
    pub user: String,
    pub workspace: String,
    /// The user's active workspace in Clockify (default when none is chosen).
    pub active: String,
}

impl<'a> Clockify<'a> {
    /// Connect as the key's user, in `workspace` (must be one of the user's) or the active one.
    pub async fn connect(http: &'a Client, key: &'a HeaderValue, ep: &'a Endpoints, workspace: Option<&str>) -> R<Clockify<'a>> {
        let user = request(http, key, Method::GET, base_join(&ep.api, "user")?, &[], Body::None).await
            .map_err(|f| if matches!(f.status, Some(401 | 403)) {
                Fault { message: "Clockify weigert de opgeslagen API-sleutel. Vervang hem op /account.".into(), status: f.status }
            } else { f })?
            .unwrap_or_default();
        let id = ident_v(user.get("id"))?;
        let active = ident_v(user.get("activeWorkspace").or_else(|| user.get("defaultWorkspace")))
            .map_err(|_| Fault::new("Geen actieve Clockify-werkruimte gevonden voor deze gebruiker."))?;
        let mut c = Clockify { http, key, ep, user: id, workspace: active.clone(), active };
        if let Some(w) = workspace {
            let w = ident(w)?;
            if w != c.active {
                if !c.workspaces().await?.iter().any(|r| r.get("id").and_then(Value::as_str) == Some(&w)) {
                    return fail("Deze werkruimte hoort niet bij jouw Clockify-gebruiker; kies er een uit clockify_ophalen (soort werkruimtes).");
                }
                c.workspace = w;
            }
        }
        Ok(c)
    }

    /// All workspaces the user belongs to.
    pub async fn workspaces(&self) -> R<Vec<Value>> {
        match request(self.http, self.key, Method::GET, base_join(&self.ep.api, "workspaces")?, &[], Body::None).await? {
            Some(Value::Array(rows)) if rows.len() <= 500 && rows.iter().all(Value::is_object) => Ok(rows),
            _ => fail("Onverwachte werkruimtelijst van Clockify."),
        }
    }

    pub async fn call(&self, method: Method, path: &str, query: &[(&str, String)], body: Body) -> R<Option<Value>> {
        let url = base_join(&self.ep.api, &format!("workspaces/{}/{}", self.workspace, path))?;
        request(self.http, self.key, method, url, query, body).await
    }
    /// Raw bytes of a workspace resource (e.g. an expense receipt), at most `limit` bytes.
    pub async fn download(&self, path: &str, limit: usize) -> R<Vec<u8>> {
        let url = base_join(&self.ep.api, &format!("workspaces/{}/{}", self.workspace, path))?;
        let response = self.http.get(url).header("x-api-key", self.key.clone()).header("accept", "*/*")
            .timeout(std::time::Duration::from_secs(30)).send().await
            .map_err(|_| Fault::new("Geen betrouwbaar antwoord van Clockify bij het openen van de bijlage."))?;
        let status = response.status();
        if !status.is_success() { return Err(provider_fault(status.as_u16(), &[])); }
        read_limited(response, limit, 30).await
    }
    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> R<Value> {
        self.call(Method::GET, path, query, Body::None).await?.ok_or_else(|| Fault::new("Onverwacht antwoord van Clockify."))
    }
    pub async fn report(&self, path: &str, body: Value) -> R<Value> {
        let url = base_join(&self.ep.reports, &format!("workspaces/{}/{}", self.workspace, path))?;
        request(self.http, self.key, Method::POST, url, &[], Body::Json(body)).await?
            .ok_or_else(|| Fault::new("Onverwacht rapport van Clockify."))
    }

    pub async fn page(&self, kind: &str, page: usize, params: &[(&str, String)]) -> R<Vec<Value>> {
        let task_list = kind.strip_prefix("projects/").and_then(|r| r.strip_suffix("/tasks")).is_some_and(|p| ident(p).is_ok());
        if !matches!(kind, "projects" | "clients" | "users" | "expenses/categories" | "expenses" | "tags") && !task_list {
            return fail("Onbekende lijst.");
        }
        if !(1..=MAX_PAGES).contains(&page) { return fail("Paginagrens bereikt; verklein de selectie."); }
        let mut query = vec![("page", page.to_string()), ("page-size", PAGE_SIZE.to_string())];
        query.extend(params.iter().cloned());
        let mut data = self.get(kind, &query).await?;
        if let Value::Object(mut o) = data {
            data = o.remove(if kind.ends_with("categories") { "categories" } else { "expenses" }).unwrap_or(Value::Null);
            // Live shape: {"expenses": {"count": n, "expenses": [...]}}
            if kind == "expenses" {
                if let Value::Object(mut inner) = data { data = inner.remove("expenses").unwrap_or(Value::Null); }
            }
        }
        match data {
            Value::Array(rows) if rows.len() <= PAGE_SIZE && rows.iter().all(Value::is_object) => Ok(rows),
            _ => fail("Onverwachte lijst van Clockify."),
        }
    }

    pub async fn project(&self, id: &str) -> R<Value> {
        let id = ident(id)?;
        let row = self.get(&format!("projects/{id}"), &[]).await?;
        if row.get("id").and_then(Value::as_str) != Some(&id) || row.get("archived").and_then(Value::as_bool) == Some(true) {
            return fail("Kies een bestaand, actief project.");
        }
        if row.get("workspaceId").and_then(Value::as_str).is_some_and(|w| w != self.workspace) {
            return fail("Project hoort bij een andere werkruimte.");
        }
        Ok(row)
    }

    pub async fn task(&self, project: &str, task: &str) -> R<Value> {
        let (project, task) = (ident(project)?, ident(task)?);
        let row = self.get(&format!("projects/{project}/tasks/{task}"), &[]).await?;
        if row.get("id").and_then(Value::as_str) != Some(&task)
            || row.get("projectId").and_then(Value::as_str) != Some(&project)
            || row.get("status").and_then(Value::as_str) != Some("ACTIVE")
        {
            return fail("Kies een bestaande, actieve taak binnen het gekozen project.");
        }
        Ok(row)
    }

    /// Active expense category, any kind.
    pub async fn expense_category(&self, id: &str) -> R<Value> {
        let id = ident(id)?;
        for page in 1..=MAX_PAGES {
            let rows = self.page("expenses/categories", page, &[("archived", "false".into())]).await?;
            let n = rows.len();
            if let Some(row) = rows.into_iter().find(|r| r.get("id").and_then(Value::as_str) == Some(&id)
                && r.get("archived").and_then(Value::as_bool) != Some(true))
            {
                return Ok(row);
            }
            if n < PAGE_SIZE { break; }
        }
        fail("Expensecategorie niet gevonden; controleer de categorie in Clockify.")
    }

    pub async fn km_category(&self, id: &str) -> R<Value> {
        let row = self.expense_category(id).await
            .map_err(|_| Fault::new("Kilometercategorie niet gevonden; controleer de categorie in Clockify."))?;
        if !is_km_category(&row) { return fail("Kies een kilometercategorie met een ingesteld tarief per km."); }
        Ok(row)
    }
}

pub fn is_km_category(row: &Value) -> bool {
    row.get("hasUnitPrice").and_then(Value::as_bool) == Some(true)
        && matches!(row.get("unit").and_then(Value::as_str).map(|u| u.trim().to_lowercase()).as_deref(),
            Some("km" | "kilometer" | "kilometers"))
}

// ---- time ---------------------------------------------------------------------------

/// ISO instant: with offset (must match Dutch local time) or Z, or a local
/// Europe/Amsterdam time without offset (rejected when ambiguous or non-existent).
pub fn instant(value: &str) -> R<DateTime<Utc>> {
    let bad = || Fault::new("Geef datum en tijd als JJJJ-MM-DDTHH:MM (Nederlandse tijd) of ISO met offset; vraag bij zomertijdtwijfel welke tijd bedoeld is.");
    let v = value.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(v) {
        if dt.offset().local_minus_utc() != 0 && dt.with_timezone(&ZONE).naive_local() != dt.naive_local() {
            return Err(bad());
        }
        return Ok(dt.with_timezone(&Utc));
    }
    let naive = NaiveDateTime::parse_from_str(v, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(v, "%Y-%m-%dT%H:%M"))
        .or_else(|_| NaiveDateTime::parse_from_str(v, "%Y-%m-%d %H:%M"))
        .map_err(|_| bad())?;
    ZONE.from_local_datetime(&naive).single().map(|d| d.with_timezone(&Utc)).ok_or_else(bad)
}
pub fn z(dt: DateTime<Utc>) -> String { dt.to_rfc3339_opts(SecondsFormat::Secs, true) }
pub fn local(dt: DateTime<Utc>) -> String { dt.with_timezone(&ZONE).to_rfc3339_opts(SecondsFormat::Secs, false) }
pub fn local_date(dt: DateTime<Utc>) -> NaiveDate { dt.with_timezone(&ZONE).date_naive() }

fn midnight(d: NaiveDate) -> DateTime<Tz> {
    // Midnight always exists in Europe/Amsterdam (transitions are at 02:00/03:00).
    ZONE.from_local_datetime(&d.and_hms_opt(0, 0, 0).expect("valid midnight")).earliest().expect("midnight exists")
}

pub fn date(value: &str) -> R<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").map_err(|_| Fault::new("Geef een datum als JJJJ-MM-DD."))
}

/// Inclusive date range of at most 366 days, as [start, end) in Dutch local time.
pub fn period(start: &str, end: &str) -> R<(DateTime<Tz>, DateTime<Tz>)> {
    let bad = || Fault::new("Kies een geldige periode van maximaal 366 dagen (JJJJ-MM-DD), beide dagen tellen mee.");
    let first = date(start).map_err(|_| bad())?;
    let last = date(end).map_err(|_| bad())?;
    if !(0..=365).contains(&(last - first).num_days()) { return Err(bad()); }
    Ok((midnight(first), midnight(last + Duration::days(1))))
}

// ---- helpers ------------------------------------------------------------------------

/// Stable version over the full provider row (keys sorted recursively).
/// Lowercase hex SHA-256; sha2 0.11 no longer implements LowerHex on its output.
pub fn sha256_hex(data: &[u8]) -> String { Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect() }

pub fn version(row: &Value) -> String {
    fn canonical(v: &Value) -> Value {
        match v {
            Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), canonical(v)))
                .collect::<BTreeMap<_, _>>().into_iter().collect::<Map<_, _>>()),
            Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
            other => other.clone(),
        }
    }
    let mut keys: Vec<(String, Value)> = Vec::new();
    if let Value::Object(o) = canonical(row) { keys = o.into_iter().collect(); keys.sort_by(|a, b| a.0.cmp(&b.0)); }
    let text = serde_json::to_string(&keys).unwrap_or_default();
    sha256_hex(text.as_bytes())
}
pub fn valid_version(v: &str) -> bool { v.len() == 64 && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }

/// Provider text as data: whitespace collapsed and bounded.
pub fn text(v: Option<&Value>, max: usize) -> String {
    let s = v.and_then(Value::as_str).unwrap_or("");
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(max).collect()
}

pub fn reference(row: &Value, name: &str) -> Option<String> {
    match row.get(name) {
        Some(Value::Object(o)) => o.get("id").and_then(Value::as_str).map(str::to_owned),
        _ => row.get(format!("{name}Id")).and_then(Value::as_str).map(str::to_owned),
    }
}

pub const GROUPINGS: &[&str] = &["project", "omschrijving", "tag"];

// ---- own hours ----------------------------------------------------------------------

pub struct OwnHours {
    pub result: Value,
    pub intervals: Vec<(String, DateTime<Utc>, DateTime<Utc>)>,
}

/// One own row from the complete, bounded hour list; never a partial result.
pub async fn own_entry(c: &Clockify<'_>, entry_id: &str, start: &str, end: &str) -> R<Value> {
    let entry_id = ident(entry_id)?;
    let (first, until) = period(start, end)?;
    let params = [("page-size", PAGE_SIZE.to_string()), ("timeViewMode", "TIME_SENSITIVE_VIEW".to_string()),
        ("start", z(first.with_timezone(&Utc))), ("end", z(until.with_timezone(&Utc)))];
    let (mut found, mut seen) = (None, HashSet::new());
    for page in 1..=MAX_PAGES {
        let mut q = params.to_vec();
        q.push(("page", page.to_string()));
        let rows = match c.get(&format!("user/{}/time-entries", c.user), &q).await? {
            Value::Array(r) if r.len() <= PAGE_SIZE => r,
            _ => return fail("Onverwachte urenlijst; boeking blijft onbekend."),
        };
        let n = rows.len();
        for row in rows {
            let rid = ident_v(row.get("id"))?;
            if !seen.insert(rid.clone()) || row.get("userId").and_then(Value::as_str) != Some(&c.user)
                || row.get("workspaceId").and_then(Value::as_str).is_some_and(|w| w != c.workspace)
            {
                return fail("Urenlijst is niet eenduidig eigen; boeking blijft onbekend.");
            }
            if rid == entry_id { found = Some(row); }
        }
        if n < PAGE_SIZE {
            return found.ok_or_else(|| Fault::new("Boeking ontbreekt in de volledige eigen urenlijst; uitkomst blijft onbekend."));
        }
    }
    fail("Eigen urenlijst te groot; boeking blijft onbekend.")
}

async fn tag_names(c: &Clockify<'_>, ids: &[String], names: &mut HashMap<String, String>) -> R<Vec<Value>> {
    let mut out = Vec::new();
    for tid in ids {
        if !names.contains_key(tid) {
            if names.len() >= 50 { return fail("Te veel tags in de urenperiode; kies een project of kortere periode."); }
            let data = c.get(&format!("tags/{tid}"), &[]).await?;
            if data.get("id").and_then(Value::as_str) != Some(tid) { return fail("Tag kon niet worden gecontroleerd; er wordt geen totaal getoond."); }
            names.insert(tid.clone(), text(data.get("name"), 100));
        }
        out.push(json!({"id": tid, "naam": names[tid]}));
    }
    Ok(out)
}

type Booking = (f64, String, Vec<Value>);

fn groups(bookings: &[Booking], grouping: &str) -> Value {
    type Group = (Option<String>, Map<String, Value>, f64, u64);
    let mut map: Vec<Group> = Vec::new();
    let mut add = |key: Option<String>, label: Value, secs: f64| {
        if let Some(g) = map.iter_mut().find(|g| g.0 == key) { g.2 += secs; g.3 += 1; return; }
        map.push((key, label.as_object().cloned().unwrap_or_default(), secs, 1));
    };
    for (secs, desc, tags) in bookings {
        if grouping == "omschrijving" {
            let label = if desc.is_empty() { "Zonder omschrijving" } else { desc };
            add(Some(desc.to_lowercase()), json!({"omschrijving": label}), *secs);
        } else if tags.is_empty() {
            add(None, json!({"tag_id": null, "tag": "Zonder tag"}), *secs);
        } else {
            for t in tags {
                add(t["id"].as_str().map(str::to_owned), json!({"tag_id": t["id"], "tag": t["naam"]}), *secs);
            }
        }
    }
    map.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
    let list: Vec<Value> = map.into_iter().map(|(_, mut label, secs, n)| {
        label.insert("seconden".into(), json!(secs));
        label.insert("boekingen".into(), json!(n));
        Value::Object(label)
    }).collect();
    let note = if grouping == "omschrijving" {
        "Gelijke omschrijvingen zijn samengevoegd, ongeacht hoofdletters en witruimte."
    } else {
        "Een boeking met meerdere tags telt bij elke tag mee; de som van de groepen kan hoger zijn dan het totaal."
    };
    json!({"groeperen": grouping, "groepen": list, "toelichting": note})
}

fn grouping(v: Option<&str>) -> R<&'static str> {
    match v {
        None => Ok("project"),
        Some(g) => GROUPINGS.iter().find(|x| **x == g).copied().ok_or_else(|| Fault::new("Groepeer op project, omschrijving of tag.")),
    }
}

/// Only the connected user's own hours via the regular API (no Reports).
pub async fn own_hours(c: &Clockify<'_>, start: &str, end: &str, project: Option<&str>, client: Option<&str>, group: Option<&str>) -> R<OwnHours> {
    let group = grouping(group)?;
    let (first, until) = period(start, end)?;
    let (first, until) = (first.with_timezone(&Utc), until.with_timezone(&Utc));
    if let Some(p) = project { ident(p)?; }
    if let Some(k) = client { ident(k)?; }
    let params = [("page-size", PAGE_SIZE.to_string()), ("timeViewMode", "TIME_SENSITIVE_VIEW".to_string()),
        ("start", z(first)), ("end", z(until))];
    let mut per_project: Vec<(Option<String>, Value)> = Vec::new();
    let mut seen = HashSet::new();
    let mut projects: HashMap<String, Value> = HashMap::new();
    let mut tags: HashMap<String, String> = HashMap::new();
    let mut intervals = Vec::new();
    let mut listed = Vec::new();
    let mut bookings: Vec<Booking> = Vec::new();
    for page in 1..=MAX_PAGES {
        let mut q = params.to_vec();
        q.push(("page", page.to_string()));
        let rows = match c.get(&format!("user/{}/time-entries", c.user), &q).await? {
            Value::Array(r) if r.len() <= PAGE_SIZE => r,
            _ => return fail("Onverwachte urenlijst; er wordt geen totaal getoond."),
        };
        let n = rows.len();
        for row in rows {
            let rid = ident_v(row.get("id"))?;
            if !seen.insert(rid.clone()) { return fail("Rapport veranderde tijdens het lezen; vraag het opnieuw op."); }
            if row.get("userId").and_then(Value::as_str) != Some(&c.user) {
                return fail("Clockify paste het gebruikersfilter niet toe; er wordt geen totaal getoond.");
            }
            if row.get("workspaceId").and_then(Value::as_str).is_some_and(|w| w != c.workspace) {
                return fail("Clockify gaf een andere werkruimte terug; er wordt geen totaal getoond.");
            }
            let interval = row.get("timeInterval").filter(|v| v.is_object())
                .ok_or_else(|| Fault::new("Onleesbaar boekingsinterval; er wordt geen totaal getoond."))?;
            let begin = instant(interval.get("start").and_then(Value::as_str).unwrap_or(""))?;
            let Some(end_raw) = interval.get("end").and_then(Value::as_str) else {
                if begin >= until { continue; }
                return fail("Rapport bevat een lopende timer; stop die eerst voor een definitief totaal.");
            };
            let finish = instant(end_raw)?;
            if finish <= begin { return fail("Ongeldig boekingsinterval; er wordt geen totaal getoond."); }
            if finish <= first || begin >= until { continue; }
            let pid = match row.get("projectId") { Some(Value::Null) | None => None, Some(v) => Some(ident_v(Some(v))?) };
            if project.is_some() && pid.as_deref() != project { continue; }
            let meta = match &pid {
                Some(p) => {
                    if !projects.contains_key(p) {
                        if projects.len() >= 50 { return fail("Te veel projecten in de urenperiode; kies een project."); }
                        let data = c.get(&format!("projects/{p}"), &[]).await?;
                        if data.get("id").and_then(Value::as_str) != Some(p) {
                            return fail("Project kon niet worden gecontroleerd; er wordt geen totaal getoond.");
                        }
                        projects.insert(p.clone(), data);
                    }
                    projects[p].clone()
                }
                None => json!({}),
            };
            if let Some(k) = client {
                if meta.get("clientId").and_then(Value::as_str) != Some(k) { continue; }
            }
            let (from, to) = (begin.max(first), finish.min(until));
            let secs = (to - from).num_seconds() as f64;
            match per_project.iter_mut().find(|g| g.0 == pid) {
                Some(g) => { g.1["seconden"] = json!(g.1["seconden"].as_f64().unwrap_or(0.0) + secs); }
                None => per_project.push((pid.clone(), json!({
                    "project_id": pid, "project": text(meta.get("name"), 250).chars().take(250).collect::<String>()
                        .if_empty("Zonder project"), "seconden": secs}))),
            }
            let tag_ids: Vec<String> = match row.get("tagIds") {
                None | Some(Value::Null) => vec![],
                Some(Value::Array(a)) if a.len() <= 50 => a.iter().map(|t| ident_v(Some(t))).collect::<R<_>>()?,
                _ => return fail("Onleesbare tags bij een tijdboeking; er wordt geen totaal getoond."),
            };
            let desc = text(row.get("description"), 250);
            match group {
                "tag" => bookings.push((secs, desc.clone(), tag_names(c, &tag_ids, &mut tags).await?)),
                "omschrijving" => bookings.push((secs, desc.clone(), vec![])),
                _ => {}
            }
            intervals.push((rid.clone(), begin, finish));
            listed.push((begin, rid.clone(), json!({
                "id": rid, "project_id": pid, "start": local(begin), "einde": local(finish),
                "geteld_vanaf": local(from), "geteld_tot": local(to), "seconden": secs,
                "omschrijving": desc, "tag_ids": tag_ids,
            })));
        }
        if n < PAGE_SIZE {
            listed.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
            let total: f64 = per_project.iter().map(|g| g.1["seconden"].as_f64().unwrap_or(0.0)).sum();
            let mut result = json!({
                "volledig": true, "vanaf": start, "tot": end, "tijdzone": "Europe/Amsterdam",
                "bereik": "eigen uren zichtbaar voor de gekoppelde Clockify-gebruiker",
                "boekingen": listed.len(), "seconden": total, "uren": hours(total),
                "verdeling": per_project.into_iter().map(|g| { let mut v = g.1; let s = v["seconden"].as_f64().unwrap_or(0.0); v["uren"] = json!(hours(s)); v }).collect::<Vec<_>>(),
                "intervallen": listed.into_iter().map(|l| l.2).collect::<Vec<_>>(),
            });
            if group != "project" {
                if let (Value::Object(r), Value::Object(g)) = (&mut result, groups(&bookings, group)) { r.extend(g); }
            }
            return Ok(OwnHours { result, intervals });
        }
    }
    fail("Eigen urenlijst te groot; geen volledig rapport mogelijk binnen de leesgrens.")
}

fn hours(secs: f64) -> f64 { (secs / 36.0).round() / 100.0 }

trait IfEmpty { fn if_empty(self, alt: &str) -> String; }
impl IfEmpty for String { fn if_empty(self, alt: &str) -> String { if self.is_empty() { alt.to_owned() } else { self } } }

/// Hours visible to the user via Reports (own plus colleagues, within Clockify rights).
pub async fn visible_hours(c: &Clockify<'_>, start: &str, end: &str, project: Option<&str>, client: Option<&str>, group: Option<&str>) -> R<Value> {
    let group = grouping(group)?;
    let (first, until) = period(start, end)?;
    let mut body = json!({
        "dateRangeStart": first.naive_local().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "dateRangeEnd": (until - Duration::microseconds(1)).naive_local().format("%Y-%m-%dT%H:%M:%S%.6f").to_string(),
        "timeZone": "Europe/Amsterdam", "rounding": false, "exportType": "JSON",
        // Without this, Clockify asks for amounts and refuses users who may not see them.
        "amountShown": "HIDE_AMOUNT",
    });
    if let Some(p) = project { body["projects"] = json!({"ids": [ident(p)?], "contains": "CONTAINS", "status": "ALL"}); }
    if let Some(k) = client { body["clients"] = json!({"ids": [ident(k)?], "contains": "CONTAINS", "status": "ALL"}); }
    let (first_u, until_u) = (first.with_timezone(&Utc), until.with_timezone(&Utc));
    type PerUser = ((Option<String>, Option<String>), Value);
    let mut per: Vec<PerUser> = Vec::new();
    let mut seen = HashSet::new();
    let mut bookings: Vec<Booking> = Vec::new();
    for page in 1..=MAX_PAGES {
        let mut req = body.clone();
        req["detailedFilter"] = json!({"page": page, "pageSize": PAGE_SIZE, "sortColumn": "ID"});
        let data = c.report("reports/detailed", req).await.map_err(|f| if f.status == Some(403) {
            Fault { message: "Clockify weigert collega-uren (HTTP 403): je Clockify-gebruiker mag uren van anderen niet in rapporten zien. Er wordt geen gedeeltelijk totaal getoond.".into(), status: f.status }
        } else { f })?;
        let rows = match data.get("timeentries") {
            Some(Value::Array(r)) if r.len() <= PAGE_SIZE => r.clone(),
            _ => return fail("Onverwacht urenrapport; er wordt geen totaal getoond."),
        };
        for row in &rows {
            let rid = row.get("_id").or_else(|| row.get("id")).and_then(Value::as_str).unwrap_or("").to_owned();
            if rid.is_empty() || !seen.insert(rid) { return fail("Rapport veranderde tijdens het lezen; vraag het opnieuw op."); }
            let interval = row.get("timeInterval").cloned().unwrap_or(json!({}));
            let Some(end_raw) = interval.get("end").and_then(Value::as_str) else {
                return fail("Rapport bevat een lopende timer; stop die eerst voor een definitief totaal.");
            };
            let from = instant(interval.get("start").and_then(Value::as_str).unwrap_or(""))?.max(first_u);
            let secs = ((instant(end_raw)?.min(until_u) - from).num_seconds().max(0)) as f64;
            let pid = row.get("projectId").and_then(Value::as_str).map(str::to_owned);
            let uid = row.get("userId").and_then(Value::as_str).map(str::to_owned);
            if (project.is_some() && pid.as_deref() != project) || (client.is_some() && row.get("clientId").and_then(Value::as_str) != client) {
                return fail("Clockify paste het projectfilter niet toe; er wordt geen totaal getoond.");
            }
            let key = (pid.clone(), uid.clone());
            match per.iter_mut().find(|g| g.0 == key) {
                Some(g) => { g.1["seconden"] = json!(g.1["seconden"].as_f64().unwrap_or(0.0) + secs); }
                None => per.push((key, json!({
                    "project_id": pid, "project": text(row.get("projectName"), 250).if_empty("Zonder project"),
                    "gebruiker_id": uid, "gebruiker": text(row.get("userName"), 250), "seconden": secs}))),
            }
            if group != "project" {
                let tags = if group == "tag" {
                    let list = match row.get("tags") {
                        Some(Value::Array(t)) => t.clone(),
                        _ => row.get("tagIds").and_then(Value::as_array).map(|a| a.iter().map(|id| json!({"id": id})).collect()).unwrap_or_default(),
                    };
                    list.iter().map(|t| {
                        let id = ident_v(t.get("_id").or_else(|| t.get("id")))?;
                        Ok(json!({"id": id, "naam": text(t.get("name"), 100).if_empty(&id)}))
                    }).collect::<R<Vec<_>>>()?
                } else { vec![] };
                bookings.push((secs, text(row.get("description"), 250), tags));
            }
        }
        if rows.len() < PAGE_SIZE {
            let total: f64 = per.iter().map(|g| g.1["seconden"].as_f64().unwrap_or(0.0)).sum();
            let mut result = json!({
                "volledig": true, "vanaf": start, "tot": end, "tijdzone": "Europe/Amsterdam",
                "bereik": "zichtbaar voor de gekoppelde Clockify-gebruiker", "boekingen": seen.len(),
                "seconden": total, "uren": hours(total),
                "verdeling": per.into_iter().map(|g| { let mut v = g.1; let s = v["seconden"].as_f64().unwrap_or(0.0); v["uren"] = json!(hours(s)); v }).collect::<Vec<_>>(),
            });
            if group != "project" {
                if let (Value::Object(r), Value::Object(g)) = (&mut result, groups(&bookings, group)) { r.extend(g); }
            }
            return Ok(result);
        }
    }
    fail("Rapport te groot; verklein de periode. Er wordt geen gedeeltelijk totaal getoond.")
}

// ---- expenses -----------------------------------------------------------------------

pub async fn own_expenses(c: &Clockify<'_>, start: &str, end: &str, project: Option<&str>, category: Option<&str>, client: Option<&str>) -> R<Vec<(Value, NaiveDate)>> {
    let (first, until) = period(start, end)?;
    let (first, until) = (first.date_naive(), until.date_naive());
    if let Some(k) = client { ident(k)?; }
    let mut project_clients: HashMap<String, Option<String>> = HashMap::new();
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    // Expense lists have no documented period filter: filter after a complete bounded read.
    for page in 1..=MAX_PAGES {
        let rows = c.page("expenses", page, &[]).await?;
        let n = rows.len();
        for row in rows {
            let rid = ident_v(row.get("id"))?;
            if !seen.insert(rid) { return fail("Expenses veranderden tijdens het lezen; vraag het opnieuw op."); }
            if row.get("workspaceId").and_then(Value::as_str).is_some_and(|w| w != c.workspace) {
                return fail("Expense hoort bij een andere werkruimte; er wordt geen totaal getoond.");
            }
            if ident_v(row.get("userId"))? != c.user { continue; }
            let raw = row.get("date").and_then(Value::as_str).unwrap_or("");
            let day = if raw.len() == 10 { date(raw).ok() } else { instant(raw).ok().map(local_date) }
                .ok_or_else(|| Fault::new("Onleesbare expensedatum; er wordt geen totaal getoond."))?;
            if day < first || day >= until { continue; }
            let pid = reference(&row, "project");
            if project.is_some() && pid.as_deref() != project { continue; }
            if category.is_some() && reference(&row, "category").as_deref() != category { continue; }
            if let Some(k) = client {
                let Some(p) = &pid else { continue };
                if !project_clients.contains_key(p) {
                    if project_clients.len() >= 50 { return fail("Te veel projecten in de expenseperiode; kies een project."); }
                    let data = c.get(&format!("projects/{}", ident(p)?), &[]).await?;
                    project_clients.insert(p.clone(), data.get("clientId").and_then(Value::as_str).map(str::to_owned));
                }
                if project_clients[p].as_deref() != Some(k) { continue; }
            }
            out.push((row, day));
        }
        if n < PAGE_SIZE { return Ok(out); }
    }
    fail("Te veel expenses; geen volledig totaal mogelijk binnen de leesgrens.")
}

pub fn expense_locked(row: &Value) -> bool {
    row.get("locked").and_then(Value::as_bool) == Some(true) || row.get("isLocked").and_then(Value::as_bool) == Some(true)
        || matches!(row.get("approvalStatus").and_then(Value::as_str), Some("APPROVED" | "PENDING"))
}

/// Receipt file id of an expense, if it has one.
pub fn expense_file(row: &Value) -> Option<String> {
    row.get("fileId").and_then(Value::as_str).filter(|f| !f.is_empty()).map(str::to_owned)
}

pub fn expense_summary(row: &Value, day: NaiveDate) -> Value {
    let file = expense_file(row);
    let num = |k: &str| row.get(k).filter(|v| v.is_number()).cloned().unwrap_or(Value::Null);
    json!({
        "id": row.get("id"), "datum": day.to_string(),
        "project_id": reference(row, "project"), "categorie_id": reference(row, "category"),
        "hoeveelheid": num("quantity"), "totaal": num("total"),
        "declarabel": row.get("billable").filter(|v| v.is_boolean()).cloned().unwrap_or(Value::Null),
        "vergrendeld": expense_locked(row), "omschrijving": text(row.get("notes"), 300), "versie": version(row),
        "heeft_bijlage": file.is_some(), "bijlage_id": file,
    })
}

// ---- amounts ------------------------------------------------------------------------

/// Positive decimal with a decimal point and at most `decimals` decimals, as (units, scaled).
pub fn decimal(value: &Value, name: &str, decimals: usize, max_int: usize) -> R<(String, u64, u64)> {
    let raw = match value {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let bad = || Fault::new(format!("Geef {name} als positief getal met decimale punt en hooguit {decimals} decimalen (bijv. 12.50)."));
    let (int, frac) = raw.split_once('.').unwrap_or((&raw, ""));
    if int.is_empty() || int.len() > max_int || !int.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > decimals || !frac.bytes().all(|b| b.is_ascii_digit()) || (raw.contains('.') && frac.is_empty())
    {
        return Err(bad());
    }
    let scale = 10u64.pow(decimals as u32);
    let whole: u64 = int.parse().map_err(|_| bad())?;
    let part: u64 = if frac.is_empty() { 0 } else { format!("{frac:0<decimals$}").parse().map_err(|_| bad())? };
    let scaled = whole * scale + part;
    if scaled == 0 { return Err(bad()); }
    let canonical = if frac.is_empty() { whole.to_string() } else { format!("{whole}.{frac}") };
    Ok((canonical, scaled, scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instants_follow_dutch_time() {
        // Winter: +01:00, summer: +02:00.
        assert_eq!(z(instant("2026-01-15T09:00").unwrap()), "2026-01-15T08:00:00Z");
        assert_eq!(z(instant("2026-07-15T09:00").unwrap()), "2026-07-15T07:00:00Z");
        assert_eq!(z(instant("2026-07-15T09:00:00+02:00").unwrap()), "2026-07-15T07:00:00Z");
        assert_eq!(z(instant("2026-07-15T07:00:00Z").unwrap()), "2026-07-15T07:00:00Z");
        // Offset that does not match Dutch local time.
        assert!(instant("2026-07-15T09:00:00+01:00").is_err());
        // Non-existent (spring forward) and ambiguous (fall back) local times.
        assert!(instant("2026-03-29T02:30").is_err());
        assert!(instant("2026-10-25T02:30").is_err());
        assert!(instant("morgen").is_err());
    }

    #[test]
    fn periods_are_inclusive_and_bounded() {
        let (a, b) = period("2026-03-28", "2026-03-29").unwrap();
        assert_eq!(z(a.with_timezone(&Utc)), "2026-03-27T23:00:00Z");
        assert_eq!(z(b.with_timezone(&Utc)), "2026-03-29T22:00:00Z");
        assert!(period("2026-01-02", "2026-01-01").is_err());
        assert!(period("2025-01-01", "2026-01-02").is_err());
    }

    #[test]
    fn decimals_and_ids() {
        assert_eq!(decimal(&json!("12.5"), "bedrag", 2, 6).unwrap(), ("12.5".into(), 1250, 100));
        assert_eq!(decimal(&json!(3), "bedrag", 2, 6).unwrap().1, 300);
        for bad in [json!("0"), json!("1,5"), json!("1.234"), json!("-1"), json!("1."), json!(""), json!(null)] {
            assert!(decimal(&bad, "bedrag", 2, 6).is_err(), "{bad}");
        }
        assert!(ident("abc_DEF-1").is_ok());
        assert!(ident("../x").is_err());
        assert!(ident("").is_err());
    }

    #[test]
    fn km_category_and_version() {
        assert!(is_km_category(&json!({"hasUnitPrice": true, "unit": " KM "})));
        assert!(!is_km_category(&json!({"hasUnitPrice": false, "unit": "km"})));
        assert!(!is_km_category(&json!({"hasUnitPrice": true, "unit": "uur"})));
        assert_eq!(version(&json!({"b": 1, "a": {"y": 2, "x": 1}})), version(&json!({"a": {"x": 1, "y": 2}, "b": 1})));
        assert_ne!(version(&json!({"a": 1})), version(&json!({"a": 2})));
    }

    #[test]
    fn provider_errors_never_echo_provider_text() {
        let f = provider_fault(400, br#"{"message":"secret text about projectId","errors":[{"field":"amount"}]}"#);
        assert!(f.message.contains("project") && f.message.contains("kilometers/bedrag"));
        assert!(!f.message.contains("secret"));
        assert_eq!(f.status, Some(400));
    }
}

#[cfg(test)]
mod sha256_hex_tests {
    use super::sha256_hex;

    // Known SHA-256 vectors (FIPS 180-2): the output must stay lowercase hex, as before the sha2 0.11 upgrade.
    #[test]
    fn known_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
