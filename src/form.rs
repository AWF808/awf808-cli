//! Collect a draft locally. Only an explicit confirmation creates work.
use super::{
    Client, Place, id,
    workspace::{ask, field, select},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub async fn team(client: &Client, core: &str) -> Result<Option<Value>> {
    let page = client.get(&format!("/core/v1/workspaces/{core}/teams")).await?;
    let teams = page["items"].as_array().context("Unreadable teams")?;
    let Some(n) = select("team", teams, |row| format!("{}  ·  {}", field(row, "name"), field(row, "status")))? else {
        return Ok(None);
    };
    let team_id = id(&field(&teams[n], "id"))?;
    let team = client.get(&format!("/core/v1/teams/{team_id}")).await?;
    ensure!(team["workspace_id"] == core && team["id"] == team_id, "Refresh your workspace and choose the team again");
    Ok(Some(team))
}

pub fn assignment(seat: &Value) -> String {
    if seat.is_null() {
        return "Unassigned · waits until a position is chosen".into();
    }
    let agent = if seat["assignment"].is_object() { field(&seat["assignment"], "agent_name") } else { "vacant · waits for an agent".into() };
    format!("{} · {agent}", field(seat, "name"))
}

pub fn position(team: &Value) -> Result<Option<&Value>> {
    let mut seats = team["seats"].as_array().context("Unreadable positions")?.iter().collect::<Vec<_>>();
    seats.push(&Value::Null);
    Ok(select("position", &seats, |seat| assignment(seat))?.map(|n| seats[n]))
}

pub fn same_resources(before: &Value, after: &Value) -> bool {
    ["/host", "/inference", "/compute_payer", "/inference_payer", "/connection/id", "/model", "/waits"]
        .iter()
        .all(|key| before.pointer(key) == after.pointer(key))
}

pub fn resources(info: &Value) {
    let account = match info["inference"].as_str() {
        Some("customer_account") => "your signed-in account on the computer".to_owned(),
        Some("connected_account") => field(&info["connection"], "name"),
        Some("awf808_managed") => "AWF808 managed account".to_owned(),
        _ => "unavailable".to_owned(),
    };
    println!("Execution  {} · model account: {account} · inference paid by {}", field(info, "host"), field(info, "inference_payer"));
    if info["waits"].is_object() {
        println!("Waiting    {}", field(&info["waits"], "detail"));
    }
}

pub fn text(label: &str, max: usize) -> Result<Option<String>> {
    while let Some(input) = ask(label)? {
        if input == "/cancel" {
            return Ok(None);
        }
        if !input.is_empty() && input.chars().count() <= max {
            return Ok(Some(input));
        }
        println!("Use 1 to {max} characters");
    }
    Ok(None)
}

fn criteria() -> Result<Option<Vec<Value>>> {
    let mut items: Vec<Value> = Vec::new();
    while let Some(input) = ask("Success criterion KEY=TEXT (Enter after the last)")? {
        if input == "/cancel" {
            return Ok(None);
        }
        if input.is_empty() && !items.is_empty() {
            return Ok(Some(items));
        }
        if let Some((key, text)) = input.split_once('=')
            && (1..=60).contains(&key.len())
            && key.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
            && items.iter().all(|row| row["key"] != key)
            && (1..=2000).contains(&text.trim().chars().count())
        {
            items.push(json!({"key":key,"text":text.trim(),"judgment":"check"}));
        } else {
            println!("Use a unique lowercase key and a description, e.g. total=Report the sum in total.txt");
        }
    }
    Ok(None)
}

pub async fn create(client: &Client, place: &Place, core: &str) -> Result<()> {
    let Some(mut team) = team(client, core).await? else { return Ok(()) };
    let team_id = id(&field(&team, "id"))?;
    let Some(mut seat) = position(&team)? else { return Ok(()) };
    println!("Draft · use /cancel to discard");
    let Some(mut title) = text("Title", 200)? else { return Ok(()) };
    let Some(mut instructions) = text("Instructions", 100_000)? else { return Ok(()) };
    let Some(mut checks) = criteria()? else { return Ok(()) };
    let resources_path = format!("/v1/workspaces/{}/resources", id(&place.workspace_id)?);
    loop {
        let info = client.get(&resources_path).await?;
        println!("\nDraft      {} · {}", field(&team, "name"), assignment(seat));
        println!("Title      {}\nDetails    {}", crate::plain(&title), crate::plain(&instructions));
        for item in &checks {
            println!("Criterion  {} = {}", field(item, "key"), field(item, "text"));
        }
        resources(&info);
        match ask("Type create to submit, edit title / details / criteria / position, or Enter to cancel")?.as_deref() {
            Some("create") => {
                let latest = client.get(&format!("/core/v1/teams/{team_id}")).await?;
                let fresh = client.get(&resources_path).await?;
                ensure!(latest["workspace_id"] == core && latest["id"] == team_id, "The selected team changed. Nothing created");
                if latest["revision"] != team["revision"] || latest["seats"] != team["seats"] {
                    println!("The team changed. Review the assignment again.");
                    team = latest;
                    let Some(new_seat) = position(&team)? else { return Ok(()) };
                    seat = new_seat;
                    continue;
                }
                if !same_resources(&info, &fresh) {
                    println!("Execution settings changed. Review the new settings.");
                    continue;
                }
                let mut body = json!({"title":title,"instructions":instructions,"criteria":checks,"intent":uuid::Uuid::now_v7().to_string()});
                if !seat.is_null() {
                    body["seat_id"] = id(&field(seat, "id"))?.into();
                }
                let made = client
                    .post(&format!("/core/v1/teams/{team_id}/tasks"), Some(&body))
                    .await
                    .context("Check the team board before submitting again if the reply was lost")?;
                let task = id(&field(&made["data"], "id"))?;
                println!("Created {task} · inspect with awf tasks show {task}");
                return Ok(());
            }
            Some("title") => {
                if let Some(value) = text("Title", 200)? {
                    title = value
                }
            }
            Some("details") => {
                if let Some(value) = text("Instructions", 100_000)? {
                    instructions = value
                }
            }
            Some("criteria") => {
                if let Some(value) = criteria()? {
                    checks = value
                }
            }
            Some("position") => {
                if let Some(value) = position(&team)? {
                    seat = value
                }
            }
            Some(other) if !matches!(other, "" | "/cancel" | "cancel") => println!("Choose a field or press Enter to cancel"),
            _ => {
                println!("Draft discarded");
                return Ok(());
            }
        }
    }
}
