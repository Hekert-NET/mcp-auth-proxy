//! Time Off is distinct from time entries. Keep all endpoints scoped to the key's user.
use super::*;

const LIMIT: usize = 50;

fn rows<'a>(data: &'a Value, field: &str) -> R<(&'a Vec<Value>, usize)> {
    let list = data.get(field).and_then(Value::as_array)
        .ok_or_else(|| Fault::new("Onverwachte Time Off-lijst van Clockify."))?;
    let count = data.get("count").and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| Fault::new("Clockify geeft geen betrouwbaar totaal voor Time Off."))?;
    if list.len() > LIMIT || list.iter().any(|r| !r.is_object()) || count < list.len() {
        return fail("Onverwachte Time Off-pagina van Clockify.");
    }
    Ok((list, count))
}

fn own(c: &Clockify<'_>, row: &Value) -> R<()> {
    if row["userId"].as_str() != Some(c.user.as_str()) || row["workspaceId"].as_str() != Some(c.workspace.as_str()) {
        return fail("Clockify retourneerde Time Off buiten de eigen gebruiker of werkruimte.");
    }
    Ok(())
}

// The API represents a leave period with civil dates (its examples use UTC day
// boundaries). Preserve these date labels, rather than deriving them from createdAt.
fn day(v: &Value) -> R<NaiveDate> {
    let s = v.as_str().ok_or_else(|| Fault::new("Time Off-datum ontbreekt."))?;
    if let Ok(d) = date(s) { return Ok(d); }
    DateTime::parse_from_rfc3339(s).map(|d| d.date_naive())
        .map_err(|_| Fault::new("Onverwachte Time Off-datum van Clockify."))
}

fn dates(row: &Value) -> R<(NaiveDate, NaiveDate)> {
    let p = &row["timeOffPeriod"]["period"];
    let (a, b) = (day(&p["start"])?, day(&p["end"])?);
    if b < a { return fail("Onverwachte Time Off-periode van Clockify."); }
    Ok((a, b))
}

fn request_summary(row: &Value) -> R<Value> {
    let (a, b) = dates(row)?;
    Ok(json!({
        "id": ident_v(row.get("id"))?,
        "beleid_id": ident_v(row.get("policyId"))?,
        "beleid": row["policyName"],
        "vanaf": a.to_string(), "tot": b.to_string(),
        "status": row["status"]["statusType"], "status_gewijzigd_op": row["status"]["changedAt"],
        "status_toelichting": row["status"]["note"],
        "aangemaakt_op": row["createdAt"], "opmerking": row["note"],
        "eenheid": row["timeUnit"], "saldo_mutatie": row["balanceDiff"],
        "saldo_bij_aanvraag": row["balance"], "periode_api": row["timeOffPeriod"],
    }))
}

async fn collect(c: &Clockify<'_>, requests: bool) -> R<Vec<Value>> {
    let field = if requests { "requests" } else { "balances" };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut expected = None;
    for page in 1..=MAX_PAGES {
        let data = if requests {
            // The upstream start/end filter can refer to the creation date.
            // Fetch own requests without that filter, then select the leave dates.
            c.call(Method::POST, "time-off/requests", &[], Body::Json(json!({
                "users": [c.user], "statuses": ["ALL"], "page": page, "pageSize": LIMIT
            }))).await?.ok_or_else(|| Fault::new("Leeg Time Off-antwoord."))?
        } else {
            c.get(&format!("time-off/balance/user/{}", c.user),
                &[("page", page.to_string()), ("page-size", LIMIT.to_string())]).await?
        };
        let (list, count) = rows(&data, field)?;
        if expected.replace(count).is_some_and(|n| n != count) || count > LIMIT * MAX_PAGES {
            return fail("Time Off-lijst gewijzigd of te groot; geen volledig resultaat.");
        }
        for r in list {
            own(c, r)?;
            if !seen.insert(ident_v(r.get("id"))?) { return fail("Time Off-pagina overlapt; geen volledig resultaat."); }
            out.push(r.clone());
        }
        if out.len() == count { return Ok(out); }
        if list.is_empty() || out.len() > count { return fail("Time Off-lijst onvolledig."); }
    }
    fail("Time Off-paginagrens bereikt; geen volledig resultaat.")
}

pub async fn requests(c: &Clockify<'_>, from: &str, to: &str) -> R<Value> {
    period(from, to)?;
    let (first, last) = (date(from)?, date(to)?);
    let mut result = Vec::new();
    for row in collect(c, true).await? {
        let (a, b) = dates(&row)?;
        if a <= last && b >= first {
            let mut item = request_summary(&row)?;
            item["geheel_in_periode"] = json!(a >= first && b <= last);
            result.push(item);
        }
    }
    result.sort_by(|a, b| a["vanaf"].as_str().cmp(&b["vanaf"].as_str()));
    Ok(json!({"bron": "Clockify Time Off; niet de urenregistratie", "werkruimte_id": c.workspace,
        "vanaf": from, "tot": to, "volledig": true, "aanvragen": result,
        "toelichting": "Saldo-mutatie geldt voor de gehele aanvraag, ook bij jaargrens. Eenheid is die van Clockify; niet omrekenen zonder bevestigde arbeidsduur."}))
}

pub async fn balances(c: &Clockify<'_>) -> R<Value> {
    let mut result = Vec::new();
    for r in collect(c, false).await? {
        result.push(json!({"beleid_id": ident_v(r.get("policyId"))?, "beleid": r["policyName"],
            "gearchiveerd": r["policyArchived"], "eenheid": r["policyTimeUnit"],
            "opgebouwd": r["total"], "gebruikt": r["used"], "beschikbaar": r["balance"],
            "negatieve_limiet": r["negativeBalanceLimit"], "negatieve_ruimte": r["negativeBalanceAmount"]}));
    }
    Ok(json!({"bron": "Clockify Time Off", "werkruimte_id": c.workspace, "volledig": true,
        "opgehaald_op": Utc::now().to_rfc3339(), "saldi": result,
        "toelichting": "Actuele saldi per beleid, geen historische stand op een willekeurige datum."}))
}

pub async fn history(c: &Clockify<'_>, policy: &str) -> R<Value> {
    let policy = ident(policy)?;
    if !collect(c, false).await?.iter().any(|r| r["policyId"].as_str() == Some(policy.as_str())) {
        return fail("Kies een eigen verlofbeleid uit clockify_verlofsaldi.");
    }
    let data = c.get(&format!("time-off/balance/assignment/user/{}/policy/{policy}", c.user), &[]).await?;
    // This user-and-policy endpoint returns assignments; do not treat them as a
    // computed historical snapshot or infer units/expiry from incomplete data.
    Ok(json!({"bron": "Clockify Time Off", "werkruimte_id": c.workspace,
        "beleid_id": policy, "toekenningen_api": data,
        "toelichting": "Door Clockify geretourneerde individuele saldotoekenningen; geen berekende stand per jaar."}))
}

fn create_payload(from: &str, to: &str, half: Option<&str>, note: Option<&str>) -> R<Value> {
    period(from, to)?;
    let (a, b) = (date(from)?, date(to)?);
    let half = match half.unwrap_or("hele_dag") {
        "hele_dag" => "NOT_DEFINED",
        "ochtend" if a == b => "FIRST_HALF",
        "middag" if a == b => "SECOND_HALF",
        _ => return fail("Een halve dag kan alleen op één datum (ochtend of middag)."),
    };
    let note = note.unwrap_or("");
    if note.chars().count() > 1000 { return fail("Opmerking maximaal 1000 tekens."); }
    // Calendar span, not the deducted leave amount: Clockify applies its own
    // policy, working days and holidays.
    Ok(json!({"note": note, "timeOffPeriod": {
        "period": {"start": a.to_string(), "end": b.to_string(), "days": (b-a).num_days()+1},
        "isHalfDay": half != "NOT_DEFINED", "halfDayPeriod": half
    }}))
}

pub async fn create(c: &Clockify<'_>, policy: &str, from: &str, to: &str, half: Option<&str>, note: Option<&str>, confirmed: bool) -> R<Value> {
    if !confirmed { return fail("Bevestig eerst expliciet het beleid, de datums en de opmerking met de gebruiker."); }
    let policy = ident(policy)?;
    let body = create_payload(from, to, half, note)?;
    let (first, last) = (date(from)?, date(to)?);
    let available = collect(c, false).await?;
    let p = available.iter().find(|r| r["policyId"].as_str() == Some(policy.as_str()) && r["policyArchived"].as_bool() == Some(false))
        .ok_or_else(|| Fault::new("Kies een actief eigen verlofbeleid uit clockify_verlofsaldi."))?;
    match p["policyTimeUnit"].as_str() {
        Some("DAYS") => {},
        Some("HOURS") if half.unwrap_or("hele_dag") == "hele_dag" => {},
        Some("HOURS") => return fail("Voor een urenbeleid ondersteunt MCP alleen hele verlofdagen; geef precieze uren op in Clockify."),
        _ => return fail("Onbekende eenheid van verlofbeleid."),
    }
    for r in collect(c, true).await? {
        let (a, b) = dates(&r)?;
        if a <= last && b >= first && !matches!(r["status"]["statusType"].as_str(), Some("REJECTED" | "CANCELLED" | "CANCELED" | "WITHDRAWN")) {
            return fail("Er bestaat al een mogelijk overlappende Time Off-aanvraag. Controleer die eerst in Clockify.");
        }
    }
    // Only the self-service endpoint, never the users/{id} or approval variant.
    let uncertain = || Fault::new("Uitkomst van verlofaanvraag onbekend; controleer clockify_verlofaanvragen vóór een nieuwe poging.");
    let r = c.call(Method::POST, &format!("time-off/policies/{policy}/requests"), &[], Body::Json(body)).await?
        .ok_or_else(uncertain)?;
    own(c, &r).map_err(|_| uncertain())?;
    if r["policyId"].as_str() != Some(policy.as_str()) || dates(&r).map_err(|_| uncertain())? != (first, last)
        || r["status"]["statusType"].as_str().is_none() {
        return Err(uncertain());
    }
    Ok(json!({"bron": "Clockify Time Off", "werkruimte_id": c.workspace,
        "aanvraag": request_summary(&r).map_err(|_| uncertain())?,
        "toelichting": "Ingediend; de status hierboven is door Clockify bepaald. Niet automatisch opnieuw aanvragen."}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn date_labels_and_half_day_payload() {
        assert_eq!(day(&json!("2026-03-29T00:00:00Z")).unwrap().to_string(), "2026-03-29");
        assert_eq!(create_payload("2026-12-24", "2026-12-24", Some("middag"), None).unwrap()["timeOffPeriod"]["halfDayPeriod"], "SECOND_HALF");
        assert!(create_payload("2026-12-24", "2026-12-25", Some("middag"), None).is_err());
        assert!(create_payload("2026-12-25", "2026-12-24", None, None).is_err());
    }
}
