//! Follow one saved occurrence. Leaving the terminal never cancels the work.
use crate::{
    Client, Place, download, id, plain, show,
    workspace::{ask, field, select},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

struct Screen {
    task: Value,
    runs: Value,
}

impl Screen {
    fn show(&self) {
        show::task(&self.task);
        for attempt in self.task["attempts"].as_array().into_iter().flatten() {
            let run = self.runs["items"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| r["core_attempt_id"] == attempt["id"] && r["occurrence_id"] == self.task["summary"]["id"]);
            println!(
                "\nAttempt {} · {} · {} · {}",
                attempt["number"],
                field(attempt, "agent_name"),
                field(attempt, "model"),
                field(attempt, "started_at")
            );
            if let Some(run) = run {
                println!(
                    "  Node {} · {} · model account {} · inference paid by {}",
                    field(run, "node_name"),
                    field(run, "host"),
                    field(run, "inference"),
                    field(run, "inference_payer")
                );
            } else {
                println!("  Node {} · account details unavailable", field(attempt, "node_id"));
            }
            let progress = &attempt["progress"];
            for step in progress["completed_steps"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                println!("  Done  {}", plain(step));
            }
            println!("  Note {} · next {}", field(progress, "note"), field(progress, "next_action"));
            if attempt["ended_at"].is_string() {
                println!("  Ended {} · {}", field(attempt, "end"), field(attempt, "end_reason"));
            }
            for version in attempt["evidence"].as_array().into_iter().flatten() {
                println!("  Evidence {version}");
            }
        }
    }

    fn versions<'a>(&'a self) -> Vec<&'a str> {
        let mut ids = Vec::new();
        let mut include = |value: &'a Value| {
            if let Some(s) = value.as_str()
                && !ids.contains(&s)
            {
                ids.push(s);
            }
        };
        for attempt in self.task["attempts"].as_array().into_iter().flatten() {
            for version in attempt["evidence"].as_array().into_iter().flatten() {
                include(version);
            }
        }
        for verdict in self.task["verdicts"].as_array().into_iter().flatten().filter(|v| v["effective"] == true) {
            for result in verdict["results"].as_array().into_iter().flatten() {
                for version in result["evidence"].as_array().into_iter().flatten() {
                    include(version);
                }
            }
        }
        for file in self.task["artifacts"].as_array().into_iter().flatten().filter(|v| v["accessible"] != false) {
            include(&file["id"]);
        }
        ids
    }

    async fn save(&self, client: &Client) -> Result<()> {
        let versions = self.versions();
        let Some(n) = select("file version", &versions, |v| {
            let mut files = self.task["artifacts"].as_array().into_iter().flatten();
            match files.find(|f| f["id"] == *v) {
                Some(file) => format!("{} · version {} · {v}", field(file, "name"), file["version"]),
                None => format!("Evidence {v}"),
            }
        })?
        else {
            return Ok(());
        };
        let Some(name) = ask("New file path, or Enter to cancel")? else { return Ok(()) };
        if name.is_empty() || name == "-" {
            return Ok(());
        }
        download(client, id(versions[n])?, Some(PathBuf::from(name)), false).await
    }
}

async fn snapshot(client: &Client, workspace: &str, core: &str, key: &str) -> Result<Screen> {
    let task = client.get(&format!("/core/v1/occurrences/{key}")).await?;
    ensure!(task["summary"]["id"] == key, "The task identity changed");
    let team = id(&field(&task["summary"], "team_id"))?;
    let team = client.get(&format!("/core/v1/teams/{team}")).await?;
    ensure!(team["workspace_id"] == core, "The task is outside this workspace");
    let runs = client.get(&format!("/v1/workspaces/{workspace}/runs?occurrence_id={key}&limit=200")).await?;
    Ok(Screen { task, runs })
}

pub async fn open(client: &Client, place: &Place, core: &str, named: Option<&str>) -> Result<()> {
    let workspace = id(&place.workspace_id)?;
    let key = match named {
        Some(input) => id(input)?,
        None => {
            let page = client.get(&format!("/core/v1/workspaces/{core}/work?limit=50")).await?;
            let tasks = page["items"].as_array().context("Unreadable tasks")?;
            let Some(n) = select("task", tasks, |v| format!("{} · {} · {}", field(v, "title"), field(v, "state"), field(v, "id")))? else {
                return Ok(());
            };
            id(&field(&tasks[n], "id"))?
        }
    };
    let mut shown = snapshot(client, &workspace, core, &key).await?;
    shown.show();
    loop {
        // One outstanding line read. A refresh stops immediately on input,
        // even if the network is slow. No thread reads the next screen's input.
        let mut input = tokio::task::spawn_blocking(|| ask("[d] download  [r] refresh  [Enter] back · following every 3s"));
        let command = loop {
            tokio::select! {
                line=&mut input=>break line??,
                _=tokio::time::sleep(Duration::from_secs(3))=>{}
            }
            tokio::select! {
                line=&mut input=>break line??,
                result=snapshot(client,&workspace,core,&key)=>match result {
                    Ok(next)=>{
                        if next.task!=shown.task || next.runs!=shown.runs {
                            println!();
                            next.show();
                            println!("[d] download  [r] refresh  [Enter] back");
                            shown=next;
                        }
                    }
                    Err(e)=>{
                        eprintln!("\nUpdates stopped: {}. Press Enter to return.",plain(&e.to_string()));
                        input.await??;
                        return Ok(());
                    }
                }
            }
        };
        match command.as_deref() {
            Some("d") => {
                if let Err(error) = shown.save(client).await {
                    eprintln!("Download failed: {}", plain(&error.to_string()));
                }
            }
            Some("r") => {
                shown = snapshot(client, &workspace, core, &key).await?;
                shown.show()
            }
            _ => return Ok(()),
        }
    }
}
