//! Inbox actions use the revision that the person actually reviewed.
use crate::{
    Client, form, id,
    workspace::{ask, field, select},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

fn show(request: &Value) {
    println!("\n{}  ·  {}  ·  {}", field(request, "team_name"), field(request, "task_title"), field(request, "status"));
    println!("Request     {}", field(request, "id"));
    println!("Question    {}", field(request, "question"));
    println!("Context     {}", field(request, "context"));
    println!("Effect      {}", field(request, "consequences"));
    if let Some(preview) = request["approval"].as_object() {
        println!("Proposed action and exact material\n{}", json!(preview));
    }
    let answer = &request["answer"];
    if !answer.is_null() {
        println!("Answer      {}  ·  {}", field(answer, "choice"), field(answer, "text"));
        if answer["delivered_at"].is_string() {
            println!("Delivered to {} at {}", field(&answer["delivered_to"], "name"), field(answer, "delivered_at"));
        } else {
            println!("Answer recorded. Delivery has not been confirmed.");
        }
    }
}

fn change(request: &Value) -> Result<Option<(&'static str, Value)>> {
    let revision = request["revision"].as_i64().context("Missing request revision")?;
    match ask("Type answer, defer, or Enter to go back")?.as_deref() {
        Some("defer") => {
            let Some(reason) = form::text("Reason for deferring, or /cancel", 2000)? else { return Ok(None) };
            if ask("Type defer to keep this question open")?.as_deref() == Some("defer") {
                return Ok(Some(("defer", json!({"expected_revision":revision,"reason":reason}))));
            }
        }
        Some("answer") => {
            let options = request["options"].as_array().context("Unreadable choices")?;
            let Some(n) = select("answer", options, |v| {
                let effect = if v["approves"] == true {
                    " · approves once"
                } else if v["withdraws"] == true {
                    " · stops work"
                } else {
                    ""
                };
                format!("{} · {}{effect}", field(v, "label"), field(v, "consequence"))
            })?
            else {
                return Ok(None);
            };
            let option = &options[n];
            let mut body = json!({"expected_revision":revision,"choice":option["key"].as_str().context("Missing choice")?});
            let confirm = if option["approves"] == true {
                if request["approval"]["current"] != true {
                    println!("This material is no longer current. No approval sent.");
                    return Ok(None);
                }
                "approve"
            } else if option["withdraws"] == true {
                "stop"
            } else {
                "send"
            };
            let Some(text) = ask("Explanation (optional)")? else { return Ok(None) };
            if !text.is_empty() {
                body["text"] = text.into();
            }
            println!("Your choice: {} · {}", field(option, "label"), field(&body, "text"));
            if ask(&format!("Type {confirm} to confirm, or Enter to cancel"))?.as_deref() == Some(confirm) {
                return Ok(Some(("answer", body)));
            }
        }
        _ => {}
    }
    Ok(None)
}

pub async fn receipt(client: &Client, core: &str, key: &str) -> Result<()> {
    let key = id(key)?;
    let request = client.get(&format!("/core/v1/decision-requests/{key}")).await?;
    ensure!(request["workspace_id"] == core && request["id"] == key, "This request is outside the selected workspace");
    show(&request);
    Ok(())
}

pub async fn review(client: &Client, core: &str) -> Result<()> {
    let page = client.get(&format!("/core/v1/workspaces/{core}/needs-input")).await?;
    let items = page["items"].as_array().context("Unreadable inbox")?;
    let Some(n) = select("request", items, |v| format!("{} · {} · {}", field(v, "team_name"), field(v, "question"), field(v, "status")))? else {
        return Ok(());
    };
    let key = id(&field(&items[n], "id"))?;
    let path = format!("/core/v1/decision-requests/{key}");
    let shown = client.get(&path).await?;
    ensure!(shown["workspace_id"] == core && shown["id"] == key, "This request is outside the selected workspace");
    show(&shown);
    for evidence in shown["evidence"].as_array().context("Unreadable evidence")? {
        let version = id(evidence.as_str().context("Missing evidence ID")?)?;
        match client.get(&format!("/core/v1/artifact-versions/{version}")).await {
            Ok(file) => println!("Evidence    {} · {} · awf files download {version}", field(&file, "name"), field(&file, "digest")),
            Err(_) => println!("Evidence    {version} unavailable. Check access before answering."),
        }
    }
    if shown["can_answer"] != true || !shown["answer"].is_null() {
        println!("Read only");
        return Ok(());
    }
    let Some((action, body)) = change(&shown)? else { return Ok(()) };
    let current = client.get(&path).await?;
    if current != shown {
        println!("The request changed while you reviewed it. Nothing sent.");
        show(&current);
        return Ok(());
    }
    // A writer can still race the final read. Keep the revision guard and
    // refresh on a conflict instead of automatically resubmitting the answer.
    let saved = client.post(&format!("{path}/{action}"), Some(&body)).await;
    match saved {
        Ok(reply) => {
            println!("Recorded. Checking delivery.");
            match client.get(&path).await {
                Ok(updated) => show(&updated),
                Err(_) => {
                    show(&reply["data"]);
                    println!("The latest status is unavailable.");
                }
            }
        }
        Err(error) => {
            if let Ok(updated) = client.get(&path).await
                && updated != shown
            {
                println!("The request changed. Check its latest state before trying again.");
                show(&updated);
            } else {
                return Err(error);
            }
        }
    }
    Ok(())
}
