//! Tools against a local fake of the Clockify REST API: real HTTP, JSON and multipart.
use super::*;
use axum::{body::Bytes, extract::State, http::{Method as M, StatusCode, Uri}, response::IntoResponse, Router};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Fake {
    expenses: Vec<Value>,
    pto: Vec<Value>,
    pto_writes: usize,
    entries: Vec<Value>,
    posted_forms: Vec<HashMap<String, String>>,
    posted_entries: Vec<Value>,
    put_forms: Vec<HashMap<String, String>>,
    files: HashMap<String, String>,
    /// Simulate a Clockify that ignores changeFields and changes the amount.
    mangle: bool,
    next: u32,
}
type Shared = Arc<Mutex<Fake>>;

fn form_fields(body: &[u8]) -> HashMap<String, String> {
    let text = String::from_utf8_lossy(body);
    let mut out = HashMap::new();
    for part in text.split("Content-Disposition: form-data; name=\"").skip(1) {
        let (name, rest) = part.split_once('"').unwrap();
        let value = rest.split_once("\r\n\r\n").unwrap().1.split("\r\n--").next().unwrap();
        out.insert(name.to_owned(), value.to_owned());
    }
    out
}

async fn fake(State(s): State<Shared>, method: M, uri: Uri, headers: axum::http::HeaderMap, body: Bytes) -> axum::response::Response {
    assert_eq!(headers.get("x-api-key").unwrap(), "fake-key");
    let path = uri.path().trim_start_matches("/api/v1/");
    let mut st = s.lock().unwrap();
    let ws = "workspaces/w1/";
    let json = |v: Value| axum::Json(v).into_response();
    if path == "user" { return json(json!({"id": "u1", "activeWorkspace": "w1"})); }
    if path == "workspaces" { return json(json!([{"id": "w1", "name": "Hekert"}, {"id": "w2", "name": "Klantwerk"}])); }
    if path == "workspaces/w2/projects" { return json(json!([{"id": "q1", "name": "Ander werk"}])); }
    let Some(p) = path.strip_prefix(ws) else { return StatusCode::NOT_FOUND.into_response() };
    match (method.as_str(), p) {
        ("GET", "time-off/balance/user/u1") => json(json!({"count": 1, "balances": [{
            "id": "b1", "userId": "u1", "workspaceId": "w1", "policyId": "p-vac",
            "policyName": "Vacation", "policyTimeUnit": "DAYS", "policyArchived": false,
            "total": 25, "used": 5, "balance": 20
        }]})),
        ("GET", "time-off/balance/assignment/user/u1/policy/p-vac") => json(json!([{"id":"a1","value":25}])),
        ("POST", "time-off/requests") => {
            let b: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(b["users"], json!(["u1"]));
            assert_eq!(b["statuses"], json!(["ALL"]));
            assert!(b.get("start").is_none());
            let page = b["page"].as_u64().unwrap() as usize;
            let size = b["pageSize"].as_u64().unwrap() as usize;
            let result: Vec<Value> = st.pto.iter().skip((page-1)*size).take(size).cloned().collect();
            json(json!({"count": st.pto.len(), "requests": result}))
        }
        ("POST", "time-off/policies/p-vac/requests") => {
            let b: Value = serde_json::from_slice(&body).unwrap();
            assert!(b.get("userId").is_none());
            assert!(b.get("status").is_none());
            st.pto_writes += 1;
            let r = json!({"id": "new-pto", "userId": "u1", "workspaceId": "w1",
                "policyId": "p-vac", "policyName": "Vacation", "timeUnit": "DAYS",
                "status": {"statusType":"PENDING"}, "timeOffPeriod": b["timeOffPeriod"]});
            st.pto.push(r.clone());
            json(r)
        }
        ("GET", "projects/p1") => json(json!({"id": "p1", "name": "Intern", "billable": true, "workspaceId": "w1", "clientId": "k1"})),
        ("GET", "projects/p2") => json(json!({"id": "p2", "name": "Klant", "billable": false, "workspaceId": "w1"})),
        ("GET", "clients") => json(json!([{"id": "k1", "name": "Voorbeeldorganisatie"}])),
        ("GET", "projects") => json(json!([{"id": "p1", "name": "Intern overleg", "clientId": "k1"}, {"id": "p2", "name": "Klant X"}])),
        ("GET", "expenses/categories") => json(json!({"categories": [
            {"id": "km", "name": "Kilometers", "hasUnitPrice": true, "unit": "km", "priceInCents": 23},
            {"id": "park", "name": "Parkeren", "hasUnitPrice": false}]})),
        ("POST", "expenses") => {
            let f = form_fields(&body);
            st.next += 1;
            let id = format!("e{}", st.next);
            let amount: f64 = f["amount"].parse().unwrap();
            let per_unit = f["categoryId"] == "km";
            let row = json!({"id": id, "userId": f["userId"], "workspaceId": "w1", "date": f["date"],
                "projectId": f["projectId"], "categoryId": f["categoryId"], "notes": f["notes"],
                "billable": f["billable"] == "true",
                "quantity": if per_unit { json!(amount) } else { json!(1) },
                "total": if per_unit { json!(amount * 23.0) } else { json!(amount * 100.0) }});
            st.posted_forms.push(f);
            st.expenses.push(row.clone());
            json(row)
        }
        ("GET", "expenses") => json(json!({"expenses": {"count": st.expenses.len(), "expenses": st.expenses}})),
        ("POST", "time-entries") => {
            let b: Value = serde_json::from_slice(&body).unwrap();
            st.next += 1;
            let row = json!({"id": format!("t{}", st.next), "userId": "u1", "workspaceId": "w1", "type": "REGULAR",
                "timeInterval": {"start": b["start"], "end": b["end"]}, "description": b["description"],
                "projectId": b["projectId"], "billable": b["billable"], "taskId": b.get("taskId").cloned().unwrap_or(Value::Null),
                "tagIds": b.get("tagIds").cloned().unwrap_or(json!([]))});
            st.posted_entries.push(b);
            st.entries.push(row.clone());
            json(row)
        }
        ("GET", "user/u1/time-entries") => json(Value::Array(st.entries.clone())),
        (m, p) if p.starts_with("time-entries/") => {
            let id = &p["time-entries/".len()..];
            let pos = st.entries.iter().position(|e| e["id"] == id);
            match (m, pos) {
                ("GET", Some(i)) => json(st.entries[i].clone()),
                ("PUT", Some(i)) => {
                    let b: Value = serde_json::from_slice(&body).unwrap();
                    let e = &mut st.entries[i];
                    e["timeInterval"] = json!({"start": b["start"], "end": b["end"]});
                    for (k, v) in [("description", "description"), ("projectId", "projectId"), ("billable", "billable"), ("taskId", "taskId"), ("tagIds", "tagIds")] {
                        e[k] = b[v].clone();
                    }
                    json(e.clone())
                }
                ("DELETE", Some(i)) => { st.entries.remove(i); StatusCode::NO_CONTENT.into_response() }
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
        ("PUT", p) if p.starts_with("expenses/") => {
            let id = p["expenses/".len()..].to_owned();
            let f = form_fields(&body);
            st.next += 1;
            let file_id = format!("f{}", st.next);
            let (mangle, file) = (st.mangle, f.get("file").cloned());
            let Some(i) = st.expenses.iter().position(|e| e["id"] == id.as_str()) else { return StatusCode::NOT_FOUND.into_response() };
            if f.get("changeFields").map(String::as_str) == Some("FILE") {
                if let Some(content) = file {
                    st.expenses[i]["fileId"] = json!(file_id);
                    st.files.insert(file_id, content);
                }
            }
            if mangle { st.expenses[i]["total"] = json!(1); }
            let row = st.expenses[i].clone();
            st.put_forms.push(f);
            json(row)
        }
        ("GET", p) if p.starts_with("expenses/") && p.contains("/files/") => {
            let fid = p.rsplit('/').next().unwrap();
            match st.files.get(fid) { Some(b) => b.clone().into_response(), None => StatusCode::NOT_FOUND.into_response() }
        }
        ("DELETE", p) if p.starts_with("expenses/") => {
            let id = &p["expenses/".len()..];
            st.expenses.retain(|e| e["id"] != id);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn start() -> (Endpoints, Shared) {
    let state: Shared = Arc::default();
    let app = Router::new().fallback(fake).with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let base = format!("http://{addr}");
    (Endpoints { api: Url::parse(&format!("{base}/api/v1")).unwrap(), reports: Url::parse(&format!("{base}/reports")).unwrap() }, state)
}

async fn tool(ep: &Endpoints, name: &str, args: Value) -> R<Value> {
    let http = Client::new();
    let key = HeaderValue::from_static("fake-key");
    let c = Clockify::connect(&http, &key, ep, None).await?;
    assert_eq!((c.user.as_str(), c.workspace.as_str()), ("u1", "w1"));
    tools::call(&c, name, &args).await
}

#[tokio::test]
async fn trip_books_each_direction_rounded_up_as_multipart() {
    let (ep, st) = start().await;
    let out = tool(&ep, "clockify_rit_boeken", json!({
        "heen_kilometers": "12.3", "terug_kilometers": "12.001", "heen_omschrijving": "Kantoor naar klant",
        "terug_omschrijving": "Klant naar kantoor", "project_id": "p1", "categorie_id": "km", "datum": "2026-12-15"})).await.unwrap();
    assert_eq!(out["kilometers"], 26);
    assert_eq!(out["ritten"].as_array().unwrap().len(), 2);
    let forms = &st.lock().unwrap().posted_forms;
    assert_eq!(forms.len(), 2);
    assert_eq!(forms[0]["amount"], "13");
    assert_eq!(forms[1]["amount"], "13");
    assert_eq!(forms[0]["date"], "2026-12-15T00:00:00Z");
    assert_eq!(forms[0]["billable"], "true"); // project default
    assert_eq!(forms[0]["userId"], "u1");
    assert_eq!(forms[1]["notes"], "Klant naar kantoor");
}

#[tokio::test]
async fn trip_and_expense_validate_category_kind() {
    let (ep, st) = start().await;
    let e = tool(&ep, "clockify_rit_boeken", json!({"heen_kilometers": "5", "heen_omschrijving": "x",
        "project_id": "p1", "categorie_id": "park", "datum": "2026-12-15"})).await.unwrap_err();
    assert!(e.message.contains("kilometercategorie"), "{}", e.message);
    let e = tool(&ep, "clockify_expense_boeken", json!({"bedrag": "5", "omschrijving": "x",
        "project_id": "p1", "categorie_id": "km", "datum": "2026-12-15"})).await.unwrap_err();
    assert!(e.message.contains("clockify_rit_boeken"), "{}", e.message);
    let e = tool(&ep, "clockify_expense_boeken", json!({"hoeveelheid": "5", "omschrijving": "x",
        "project_id": "p1", "categorie_id": "park", "datum": "2026-12-15"})).await.unwrap_err();
    assert!(e.message.contains("geef bedrag"), "{}", e.message);
    assert!(st.lock().unwrap().posted_forms.is_empty(), "nothing may be booked after a validation error");
}

#[tokio::test]
async fn expense_book_list_and_delete_with_version() {
    let (ep, st) = start().await;
    let out = tool(&ep, "clockify_expense_boeken", json!({"bedrag": "7.50", "omschrijving": "Parkeren centrum",
        "project_id": "p2", "categorie_id": "park", "datum": "2026-12-14"})).await.unwrap();
    assert_eq!(out["bedrag"], "7.50");
    assert_eq!(st.lock().unwrap().posted_forms[0]["billable"], "false");
    let list = tool(&ep, "clockify_expenses_ophalen", json!({"vanaf": "2026-12-01", "tot": "2026-12-31"})).await.unwrap();
    let item = &list["expenses"][0];
    assert_eq!(item["datum"], "2026-12-14");
    let stale = tool(&ep, "clockify_expense_verwijderen", json!({"id": item["id"], "datum": "2026-12-14", "versie": "0".repeat(64)})).await.unwrap_err();
    assert!(stale.message.contains("gewijzigd"));
    let del = tool(&ep, "clockify_expense_verwijderen", json!({"id": item["id"], "datum": "2026-12-14", "versie": item["versie"]})).await.unwrap();
    assert_eq!(del["verwijderd"], true);
    assert!(st.lock().unwrap().expenses.is_empty());
    let report = tool(&ep, "clockify_rapport", json!({"soort": "expenses", "vanaf": "2026-12-01", "tot": "2026-12-31"})).await.unwrap();
    assert_eq!(report["aantal_expenses"], 0);
}

#[tokio::test]
async fn time_booking_uses_dutch_time_reads_back_and_reports() {
    let (ep, st) = start().await;
    let out = tool(&ep, "clockify_tijd_boeken", json!({"project_id": "p1", "start": "2026-12-15T09:00",
        "einde": "2026-12-15T10:30", "omschrijving": "Standup en overleg"})).await.unwrap();
    assert_eq!(out["afwijking"], false);
    assert_eq!(out["start"], "2026-12-15T09:00:00+01:00");
    assert_eq!(st.lock().unwrap().posted_entries[0]["start"], "2026-12-15T08:00:00Z");
    let report = tool(&ep, "clockify_rapport", json!({"soort": "uren", "vanaf": "2026-12-15", "tot": "2026-12-15", "groeperen": "omschrijving"})).await.unwrap();
    assert_eq!(report["seconden"], 5400.0);
    assert_eq!(report["uren"], 1.5);
    assert_eq!(report["groepen"][0]["omschrijving"], "Standup en overleg");
    // Shorten to 10:00 and book the rest on another project.
    let id = out["id"].as_str().unwrap();
    let read = tool(&ep, "clockify_tijd_ophalen", json!({"id": id})).await.unwrap();
    let short = tool(&ep, "clockify_tijd_inkorten", json!({"id": id, "versie": read["versie"], "einde": "2026-12-15T10:00", "rest_project_id": "p2"})).await.unwrap();
    assert_eq!(short["ingekort"]["einde"], "2026-12-15T10:00:00+01:00");
    assert_eq!(short["restant"]["start"], "2026-12-15T10:00:00+01:00");
    let entries = st.lock().unwrap().entries.clone();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1]["projectId"], "p2");
    assert_eq!(entries[1]["description"], "Standup en overleg");
    // An overlapping own entry blocks shortening before any write.
    tool(&ep, "clockify_tijd_boeken", json!({"project_id": "p2", "start": "2026-12-15T09:45",
        "einde": "2026-12-15T10:15", "omschrijving": "Dubbel"})).await.unwrap();
    let read = tool(&ep, "clockify_tijd_ophalen", json!({"id": id})).await.unwrap();
    let e = tool(&ep, "clockify_tijd_inkorten", json!({"id": id, "versie": read["versie"], "einde": "2026-12-15T09:30", "rest_project_id": "p2"})).await.unwrap_err();
    assert!(e.message.contains("overlapt"), "{}", e.message);
    let unchanged = tool(&ep, "clockify_tijd_ophalen", json!({"id": id})).await.unwrap();
    assert_eq!(unchanged["versie"], read["versie"]);
    // Delete with the current version; the entry must really be gone.
    let del = tool(&ep, "clockify_tijd_verwijderen", json!({"id": id, "versie": unchanged["versie"]})).await.unwrap();
    assert_eq!(del["verwijderd"]["verwijderd"], true);
    assert!(!st.lock().unwrap().entries.iter().any(|e| e["id"] == id));
}

#[tokio::test]
async fn fetch_filters_and_mcp_reports_tool_errors() {
    let (ep, _) = start().await;
    let out = tool(&ep, "clockify_ophalen", json!({"soort": "projecten", "zoek": "intern"})).await.unwrap();
    assert_eq!(out["gegevens"].as_array().unwrap().len(), 1);
    let cats = tool(&ep, "clockify_ophalen", json!({"soort": "categorieen"})).await.unwrap();
    assert_eq!(cats["gegevens"][0]["unit"], "km");
    let http = Client::new();
    let key = HeaderValue::from_static("fake-key");
    let call = |args: Value| json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "clockify_ophalen", "arguments": args}});
    let mcp::Reply::Message(ok) = mcp::respond(&http, &key, &ep, "", &call(json!({"soort": "clients"}))).await else { panic!() };
    assert_eq!(ok["result"]["isError"], false);
    let mcp::Reply::Message(bad) = mcp::respond(&http, &key, &ep, "", &call(json!({"soort": "projecten", "extra": 1}))).await else { panic!() };
    assert_eq!(bad["result"]["isError"], true);
    let mcp::Reply::Message(init) = mcp::respond(&http, &key, &ep, "x", &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})).await else { panic!() };
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert!(matches!(mcp::respond(&http, &key, &ep, "", &json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await, mcp::Reply::Accepted));
    let mcp::Reply::Message(unknown) = mcp::respond(&http, &key, &ep, "", &json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"maps_route"}})).await else { panic!() };
    assert_eq!(unknown["error"]["code"], -32602);
}

#[tokio::test]
async fn workspaces_can_be_listed_and_chosen() {
    let (ep, _) = start().await;
    let list = tool(&ep, "clockify_ophalen", json!({"soort": "werkruimtes"})).await.unwrap();
    assert_eq!(list["gegevens"].as_array().unwrap().len(), 2);
    assert_eq!(list["gegevens"][0]["actief"], true);
    assert_eq!(list["gegevens"][1]["actief"], false);
    let http = Client::new();
    let key = HeaderValue::from_static("fake-key");
    let call = |w: &str| json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "clockify_ophalen", "arguments": {"soort": "projecten", "werkruimte_id": w}}});
    let mcp::Reply::Message(other) = mcp::respond(&http, &key, &ep, "", &call("w2")).await else { panic!() };
    assert_eq!(other["result"]["isError"], false, "{other}");
    assert_eq!(other["result"]["structuredContent"]["werkruimte_id"], "w2");
    assert_eq!(other["result"]["structuredContent"]["gegevens"][0]["id"], "q1");
    let mcp::Reply::Message(foreign) = mcp::respond(&http, &key, &ep, "", &call("w9")).await else { panic!() };
    assert_eq!(foreign["result"]["isError"], true);
}

fn pdf_b64(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(format!("%PDF-1.4\n{text}\n%%EOF\n"))
}

async fn booked_parking(ep: &Endpoints) -> Value {
    tool(ep, "clockify_expense_boeken", json!({"bedrag": "21.78", "omschrijving": "Claude abonnement",
        "project_id": "p2", "categorie_id": "park", "datum": "2026-11-20"})).await.unwrap();
    let list = tool(ep, "clockify_expenses_ophalen", json!({"vanaf": "2026-11-20", "tot": "2026-11-20"})).await.unwrap();
    list["expenses"][0].clone()
}

#[tokio::test]
async fn receipt_is_attached_to_the_same_expense_and_opens() {
    let (ep, st) = start().await;
    let item = booked_parking(&ep).await;
    assert_eq!(item["heeft_bijlage"], false);
    let out = tool(&ep, "clockify_expense_bijlage_toevoegen", json!({"id": item["id"], "datum": "2026-11-20",
        "versie": item["versie"], "bestand_base64": pdf_b64("factuur"), "bestandsnaam": "Claude nov.pdf"})).await.unwrap();
    assert_eq!(out["id"], item["id"]);
    assert_eq!(out["bijlage_opent"], true);
    assert_eq!(out["identiek"], true);
    assert_eq!(out["vervangen"], false);
    let put = st.lock().unwrap().put_forms[0].clone();
    assert_eq!(put["changeFields"], "FILE");
    assert_eq!(put["amount"], "21.78");
    assert_eq!(put["categoryId"], "park");
    assert_eq!(put["projectId"], "p2");
    assert_eq!(put["date"], "2026-11-20T00:00:00Z");
    assert_eq!(put["notes"], "Claude abonnement");
    assert!(put["file"].starts_with("%PDF-"));
    let list = tool(&ep, "clockify_expenses_ophalen", json!({"vanaf": "2026-11-01", "tot": "2026-11-30"})).await.unwrap();
    let after = &list["expenses"].as_array().unwrap();
    assert_eq!(after.len(), 1, "no second expense");
    assert_eq!(after[0]["heeft_bijlage"], true);
    assert_eq!(after[0]["bijlage_id"], out["bijlage_id"]);
    for k in ["id", "datum", "project_id", "categorie_id", "totaal", "hoeveelheid", "omschrijving"] { assert_eq!(after[0][k], item[k], "{k}"); }
    // A second receipt never silently overwrites the first one.
    let again = tool(&ep, "clockify_expense_bijlage_toevoegen", json!({"id": item["id"], "datum": "2026-11-20",
        "versie": after[0]["versie"], "bestand_base64": pdf_b64("nieuw")})).await.unwrap_err();
    assert!(again.message.contains("al een bijlage"), "{}", again.message);
    assert_eq!(st.lock().unwrap().put_forms.len(), 1);
    let replaced = tool(&ep, "clockify_expense_bijlage_toevoegen", json!({"id": item["id"], "datum": "2026-11-20",
        "versie": after[0]["versie"], "bestand_base64": pdf_b64("nieuw"), "vervangen": true})).await.unwrap();
    assert_eq!(replaced["vervangen"], true);
    assert_ne!(replaced["bijlage_id"], out["bijlage_id"]);
}

#[tokio::test]
async fn receipt_input_is_checked_before_any_write() {
    let (ep, st) = start().await;
    let item = booked_parking(&ep).await;
    let base = |extra: Value| { let mut a = json!({"id": item["id"], "datum": "2026-11-20", "versie": item["versie"]});
        a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone()); a };
    let only_id = tool(&ep, "clockify_expense_bijlage_toevoegen", base(json!({"bestand": {"file_id": "file-abc"}}))).await.unwrap_err();
    assert!(only_id.message.contains("geen upload"), "{}", only_id.message);
    let html = { use base64::Engine as _; base64::engine::general_purpose::STANDARD.encode("<html>niet een pdf</html>") };
    assert!(tool(&ep, "clockify_expense_bijlage_toevoegen", base(json!({"bestand_base64": html}))).await.unwrap_err().message.contains("geen volledige pdf"));
    assert!(tool(&ep, "clockify_expense_bijlage_toevoegen", base(json!({}))).await.is_err());
    assert!(tool(&ep, "clockify_expense_bijlage_toevoegen", base(json!({"bestand": {"download_url": "https://127.0.0.1/x.pdf"}}))).await
        .unwrap_err().message.contains("openbaar"));
    assert!(tool(&ep, "clockify_expense_bijlage_toevoegen", base(json!({"bestand_base64": pdf_b64("x"), "versie": "0".repeat(64)}))).await
        .unwrap_err().message.contains("gewijzigd"));
    assert!(st.lock().unwrap().put_forms.is_empty(), "nothing may be written after a validation error");
}

#[tokio::test]
async fn receipt_reports_a_changed_amount() {
    let (ep, st) = start().await;
    let item = booked_parking(&ep).await;
    st.lock().unwrap().mangle = true;
    let e = tool(&ep, "clockify_expense_bijlage_toevoegen", json!({"id": item["id"], "datum": "2026-11-20",
        "versie": item["versie"], "bestand_base64": pdf_b64("x")})).await.unwrap_err();
    assert!(e.message.contains("bedrag") && e.message.contains("niet opnieuw"), "{}", e.message);
}

#[tokio::test]
async fn time_off_reads_all_own_pages_and_uses_leave_dates() {
    let (ep, st) = start().await;
    {
        let mut f = st.lock().unwrap();
        for i in 0..51 {
            f.pto.push(json!({"id":format!("pto-{i}"), "userId":"u1", "workspaceId":"w1", "policyId":"p-vac",
                "policyName":"Vacation", "createdAt":"2025-11-01T10:00:00Z", "timeUnit":"DAYS",
                "balanceDiff":1, "status":{"statusType": if i == 50 {"REJECTED"} else {"APPROVED"}},
                "timeOffPeriod":{"period":{"start": if i == 50 {"2026-01-01"} else {"2025-12-01"},
                    "end": if i == 50 {"2026-01-01"} else {"2025-12-01"}}}}));
        }
    }
    let out = tool(&ep, "clockify_verlofaanvragen", json!({"vanaf":"2026-01-01","tot":"2026-12-31"})).await.unwrap();
    assert_eq!(out["aanvragen"].as_array().unwrap().len(), 1);
    assert_eq!(out["aanvragen"][0]["status"], "REJECTED");
    let balances = tool(&ep, "clockify_verlofsaldi", json!({})).await.unwrap();
    assert_eq!(balances["saldi"][0]["beschikbaar"], 20);
    assert!(tool(&ep, "clockify_verloftoekenningen", json!({"beleid_id":"p-vac"})).await.is_ok());
    assert!(tool(&ep, "clockify_verloftoekenningen", json!({"beleid_id":"other"})).await.is_err());
    st.lock().unwrap().pto[0]["userId"] = json!("other");
    assert!(tool(&ep, "clockify_verlofaanvragen", json!({"vanaf":"2026-01-01","tot":"2026-12-31"})).await.is_err());
}

#[tokio::test]
async fn time_off_create_needs_confirmation_and_blocks_duplicates() {
    let (ep, st) = start().await;
    let mut args = json!({"beleid_id":"p-vac","vanaf":"2026-12-30","tot":"2026-12-30","bevestigd":false});
    assert!(tool(&ep, "clockify_verlof_aanvragen", args.clone()).await.is_err());
    assert_eq!(st.lock().unwrap().pto_writes, 0);
    args["bevestigd"] = json!(true);
    let result = tool(&ep, "clockify_verlof_aanvragen", args.clone()).await.unwrap();
    assert_eq!(result["aanvraag"]["status"], "PENDING");
    assert!(tool(&ep, "clockify_verlof_aanvragen", args).await.is_err());
    assert_eq!(st.lock().unwrap().pto_writes, 1);
}
