//! A line-oriented terminal. No raw mode, shell evaluation or model calls.
use crate::{Client, Place, Session, Store, choose, id, login, memberships, plain, show};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::io::{self, Write};

pub fn ask(label: &str) -> Result<Option<String>> {
    print!("{label} > ");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim().to_owned()))
}

pub fn select<T>(label: &str, choices: &[T], name: impl Fn(&T) -> String) -> Result<Option<usize>> {
    if choices.is_empty() {
        println!("No {label} available");
        return Ok(None);
    }
    for (i, item) in choices.iter().enumerate() {
        println!("  {}  {}", i + 1, plain(&name(item)).replace(['\n', '\t'], " "));
    }
    while let Some(input) = ask(&format!("Choose {label} by number, or Enter to go back"))? {
        if matches!(input.as_str(), "" | "q" | "/back") {
            return Ok(None);
        }
        if let Ok(n) = input.parse::<usize>()
            && (1..=choices.len()).contains(&n)
        {
            return Ok(Some(n - 1));
        }
        println!("Enter a number from 1 to {}", choices.len());
    }
    Ok(None)
}

pub fn field(value: &Value, key: &str) -> String {
    plain(value[key].as_str().unwrap_or("—")).replace(['\n', '\t'], " ")
}

pub async fn open(store: &Store, server: &str, known: Option<Session>, named: Option<&str>) -> Result<()> {
    let mut session = match known {
        Some(session) => session,
        None => {
            login(store, server, None, None, &show::Out { json: false }).await?;
            store.get(server)?.context("Sign in to continue")?
        }
    };
    let client = Client::new(server, Some(session.token.clone()))?;
    let places: Vec<_> = memberships(&client.get("/v1/me").await?)?.into_iter().filter(|p| p.status == "active").collect();
    ensure!(!places.is_empty(), "No active workspace yet. Open AWF808 Cloud to check your access");
    let choose_place = || select("workspace", &places, |p| format!("{}  ·  {}  ·  {}", p.workspace_name, p.role, p.workspace_id));
    let mut place = match named {
        Some(name) => choose(&places, Some(name))?,
        None => match choose(&places, session.workspace.as_deref()) {
            Ok(p) => p,
            Err(_) => {
                let Some(n) = choose_place()? else { return Ok(()) };
                &places[n]
            }
        },
    };
    let mut save = named.is_none() && session.workspace.as_ref() != Some(&place.workspace_id);
    loop {
        let workspace = client.get(&format!("/v1/workspaces/{}", id(&place.workspace_id)?)).await?;
        let core = id(workspace["core_workspace_id"].as_str().context("This workspace is still being prepared")?)?;
        overview(&client, place, &core).await?;
        if save {
            session.workspace = Some(place.workspace_id.clone());
            store.put(server, Some(session.clone()))?;
        }
        save = false;
        loop {
            let Some(cmd) = ask("awf  [t] teams  [n] new  [f] follow  [i] inbox  [w] workspaces  [r] refresh  [?] help  [q] quit")? else {
                return Ok(());
            };
            match cmd.as_str() {
                "q" | "/quit" => return Ok(()),
                "r" | "/refresh" | "" => break,
                cmd if cmd.starts_with("/receipt ") => crate::inbox::receipt(&client, &core, cmd.trim_start_matches("/receipt ").trim()).await?,
                "i" | "/inbox" if place.role == "reader" => println!("Readers cannot open Needs Input"),
                "i" | "/inbox" => crate::inbox::review(&client, &core).await?,
                "f" | "/follow" => crate::follow::open(&client, place, &core, None).await?,
                cmd if cmd.starts_with("/follow ") => {
                    crate::follow::open(&client, place, &core, Some(cmd.trim_start_matches("/follow ").trim())).await?
                }
                "/delegate" => {
                    if let Err(e) = crate::delegate::request(&client, place, &core).await {
                        eprintln!("{} · /new remains available", plain(&format!("{e:#}")));
                    }
                }
                cmd if cmd.starts_with("/proposal ") => {
                    if let Err(e) = crate::delegate::review(&client, place, &core, cmd.trim_start_matches("/proposal ").trim()).await {
                        eprintln!("{} · /new remains available", plain(&format!("{e:#}")));
                    }
                }
                "n" | "/new" => crate::form::create(&client, place, &core).await?,
                "t" | "/teams" => inspect_team(&client, &core).await?,
                "w" | "/workspaces" => {
                    if let Some(n) = choose_place()? {
                        place = &places[n];
                        save = true;
                        break;
                    }
                }
                "?" | "/help" => println!(
                    "/receipt ID  Check delivery of a recorded answer\n/inbox       Review questions and approvals\n/follow      Watch a task or reopen it with /follow ID\n/delegate    Ask a manager for a proposal\n/proposal ID Review a completed proposal\n/new         Draft and review a task\n/teams       Inspect a team and its positions\n/workspaces  Change the saved workspace\n/refresh     Fetch the overview again\n/quit        Leave work running"
                ),
                _ => println!("Type /help for commands"),
            }
        }
    }
}

async fn overview(client: &Client, place: &Place, core: &str) -> Result<()> {
    let root = format!("/core/v1/workspaces/{core}");
    let data = client.get(&format!("{root}/overview")).await?;
    println!("\n{}   ·   {}", plain(&place.workspace_name), plain(&place.role));
    for (key, label) in [("running", "In progress"), ("ready", "Ready"), ("completed", "Completed")] {
        let rows = data[key].as_array().context("Unreadable workspace overview")?;
        println!("\n{label}  ·  {}", rows.len());
        for item in rows.iter().take(5) {
            println!("  {}  ·  {}  ·  {}", field(item, "title"), field(item, "agent_name"), field(item, "id"));
        }
    }
    if place.role != "reader" {
        let inbox = client.get(&format!("{root}/needs-input")).await?;
        println!("\nNeeds Input");
        let requests = inbox["items"].as_array().context("Unreadable inbox")?;
        let mut pending = requests.iter().filter(|r| matches!(r["status"].as_str(), Some("open" | "deferred"))).peekable();
        if pending.peek().is_none() {
            println!("  No open questions");
        }
        for question in pending.take(5) {
            println!("  {}  ·  {}", field(question, "team_name"), field(question, "question"));
        }
    }
    println!("\nRecent activity");
    for event in data["events"].as_array().context("Unreadable activity")?.iter().take(5) {
        println!("  {}  {}", field(event, "at"), field(event, "kind"));
    }
    Ok(())
}

async fn inspect_team(client: &Client, core: &str) -> Result<()> {
    let Some(team) = crate::form::team(client, core).await? else { return Ok(()) };
    println!("{}  ·  {}\n{}", field(&team, "name"), field(&team, "status"), field(&team, "goal"));
    let seats = team["seats"].as_array().context("Unreadable positions")?;
    for seat in seats {
        println!("  {}  ·  {}", field(seat, "name"), field(seat, "id"));
    }
    Ok(())
}
