//! What people see. Programs use `--json`.

use crate::api::plain;
use anyhow::Result;
use serde_json::Value;
use std::io::Write;

pub struct Out {
    pub json: bool,
}

impl Out {
    pub fn value(&self, value: &Value) -> Result<()> {
        writeln!(std::io::stdout().lock(), "{}", serde_json::to_string_pretty(value)?)?;
        Ok(())
    }

    /// Prints the entries of a page with these fields.
    pub fn list(&self, page: &Value, columns: &[(&str, &str)]) -> Result<()> {
        if self.json {
            return self.value(page);
        }
        let heads: Vec<&str> = columns.iter().map(|c| c.0).collect();
        let items = page["items"].as_array().into_iter().flatten();
        let cell = |item: &Value, key: &str| match (key, item[key].as_str()) {
            ("harness", Some(id)) => harness_name(id).to_owned(),
            _ => text(&item[key]),
        };
        table(&heads, items.map(|item| columns.iter().map(|&(_, key)| cell(item, key)).collect()));
        Ok(())
    }
}

fn harness_name(id: &str) -> &str {
    match id {
        "codex" => "Codex",
        "claude_code" => "Claude Code",
        "opencode" => "OpenCode",
        "awf808_native" => "AWF808 Native",
        "antigravity" => "Antigravity",
        "github_copilot" => "GitHub Copilot",
        "cursor" => "Cursor",
        "pi" => "Pi",
        "hermes" => "Hermes",
        "openclaw" => "OpenClaw",
        other => other,
    }
}

pub fn models(nodes: &Value) {
    let mut rows = Vec::new();
    for node in nodes["items"].as_array().into_iter().flatten() {
        let caps = &node["capabilities"];
        if node["status"] != "active" || node["online"] != true || caps["isolation"]["enforced"] != true {
            continue;
        }
        for report in caps["harnesses"].as_array().into_iter().flatten().filter(|h| h["ready"] == true) {
            let harness = harness_name(at(report, "/harness"));
            for model in report["models"].as_array().into_iter().flatten() {
                rows.push(vec![text(&node["name"]), harness.into(), text(&model["model"])]);
            }
        }
    }
    table(&["NODE", "HARNESS", "MODEL"], rows.into_iter());
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => "-".into(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub fn table(heads: &[&str], rows: impl Iterator<Item = Vec<String>>) {
    let line = |cell: &str| plain(cell).replace(['\n', '\t'], " ");
    let rows: Vec<Vec<String>> = rows.map(|row| row.iter().map(|cell| line(cell)).collect()).collect();
    if rows.is_empty() {
        println!("Nothing to show");
        return;
    }
    let width = |n: usize| rows.iter().map(|r| r[n].chars().count()).chain([heads[n].len()]).max().unwrap_or(0);
    let widths: Vec<usize> = (0..heads.len()).map(width).collect();
    let print = |cells: Vec<&str>| {
        let cells: Vec<String> = cells.iter().zip(&widths).map(|(cell, width)| format!("{cell:<width$}")).collect();
        println!("{}", cells.join("  ").trim_end());
    };
    print(heads.to_vec());
    rows.iter().for_each(|row| print(row.iter().map(String::as_str).collect()));
}

fn at<'a>(value: &'a Value, path: &str) -> &'a str {
    value.pointer(path).and_then(Value::as_str).unwrap_or_default()
}

pub fn status(me: &Value, workspace: Option<&str>, resources: Option<&Value>) {
    let email = at(me, "/user/email");
    println!("Person     {}{}", plain(at(me, "/user/display_name")), if email.is_empty() { String::new() } else { format!(" ({})", plain(email)) });
    println!("Plan       {}", if at(me, "/plan") == "pro" { "Pro (pilot)" } else { "Free" });
    if at(me, "/status") != "active" {
        println!("Account    {}", plain(at(me, "/status")));
    }
    println!("Workspace  {}", workspace.map_or("none chosen".into(), plain));
    let Some(shown) = resources else { return };
    println!(
        "Execution  {}",
        if at(shown, "/host") == "managed" { "managed node, paid by the AWF808 pilot" } else { "your own computer and provider account" }
    );
    match shown.pointer("/waits/detail").and_then(Value::as_str) {
        Some(why) => println!("Waits      {}", plain(why)),
        None => println!("Waits      nothing. Work can run"),
    }
    if shown["earlier_work_waits"] == true {
        println!("           Work from your time with Pro waits until you move it in the browser");
    }
}

pub fn task(shown: &Value) {
    let summary = &shown["summary"];
    println!("{}", plain(at(summary, "/title")));
    println!("ID         {}", at(summary, "/id"));
    println!("State      {}", at(summary, "/state"));
    println!("Position   {} ({})", plain(at(summary, "/seat_name")), plain(at(summary, "/agent_name")));
    println!("Attempts   {}", summary["attempts"]);
    if let Some(outcome) = shown.pointer("/outcome/summary").and_then(Value::as_str) {
        println!("Result     {}", plain(outcome));
    }
    for blocker in summary["blockers"].as_array().into_iter().flatten() {
        println!("Waits for  {}. {}", plain(at(blocker, "/description")), plain(at(blocker, "/next_step")));
    }
    for verdict in shown["verdicts"].as_array().into_iter().flatten().filter(|v| v["effective"] == true) {
        for result in verdict["results"].as_array().into_iter().flatten() {
            let evidence: Vec<&str> = result["evidence"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            println!("Criterion  {}: {} {}", plain(at(result, "/criterion")), at(result, "/result"), evidence.join(" "));
        }
    }
    for file in shown["artifacts"].as_array().into_iter().flatten() {
        println!("File       {} version {}  {}", plain(at(file, "/name")), file["version"], at(file, "/id"));
    }
}
