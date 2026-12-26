//! `awf` manages your own AWF808 Cloud workspace from the terminal.

mod api;
mod delegate;
mod follow;
mod form;
mod inbox;
mod session;
mod show;
mod template;
mod workspace;

use anyhow::{Context, Result, bail, ensure};
use api::{Client, plain};
use clap::{Args, Parser, Subcommand};
use serde::Deserialize;
use serde_json::{Value, json};
use session::{Session, Store};
use sha2::{Digest, Sha256};
use std::{
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};

#[derive(Parser)]
#[command(name = "awf", version, about = "Work with your AWF808 Cloud workspace from the terminal")]
struct Cli {
    /// Print the answer of the service as JSON
    #[arg(long, global = true)]
    json: bool,
    /// Workspace for this command, by name or ID
    #[arg(long, short, global = true, env = "AWF_WORKSPACE")]
    workspace: Option<String>,
    /// Address of AWF808 Cloud
    #[arg(long, global = true, env = "AWF_SERVER", default_value = api::SERVER, hide = true)]
    server: String,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Browse your workspace one line at a time. The default in a terminal
    Interactive,
    /// Sign in. You approve this computer in the browser
    Login {
        /// Name of this computer in the list of your terminals
        #[arg(long)]
        label: Option<String>,
    },
    /// End the sign-in of this computer
    Logout,
    /// Show who is signed in, the plan and what work waits for
    Status,
    /// List your workspaces, or choose one
    #[command(alias = "workspace")]
    Workspaces {
        #[command(subcommand)]
        action: Option<Workspaces>,
    },
    /// List the teams of the workspace
    Teams,
    /// List the agents of the workspace
    Agents,
    /// List the execution nodes of the workspace
    Nodes {
        /// In the table, show the harnesses and models ready on connected nodes
        #[arg(long)]
        models: bool,
    },
    /// Preview, add and check portable templates
    Template {
        #[command(subcommand)]
        action: template::Action,
    },
    /// List, inspect, create or cancel tasks
    #[command(alias = "task")]
    Tasks {
        #[command(subcommand)]
        action: Tasks,
    },
    /// Download files that agents published
    #[command(alias = "file")]
    Files {
        #[command(subcommand)]
        action: Files,
    },
    /// Show which node, model and payer each attempt really used
    Runs {
        /// Only the attempts of this task
        task: Option<String>,
    },
}

#[derive(Subcommand)]
enum Workspaces {
    List,
    /// Use this workspace from now on
    Use {
        workspace: String,
    },
}

#[derive(Subcommand)]
enum Tasks {
    List {
        /// ready, in_progress, waiting, done, cancelled or could_not_complete
        #[arg(long)]
        state: Option<String>,
        /// Words in the title
        #[arg(long)]
        search: Option<String>,
        #[arg(long, default_value_t = 25, value_parser = clap::value_parser!(u32).range(1..=100))]
        limit: u32,
    },
    Show {
        task: String,
    },
    Create(Create),
    /// Cancel a task that is not finished
    Cancel {
        task: String,
        #[arg(long)]
        reason: String,
    },
}

#[derive(Args)]
struct Create {
    title: String,
    /// Team by name or ID
    #[arg(long)]
    team: String,
    /// Position in the team by name or ID. Without one, nobody starts the task
    #[arg(long)]
    seat: Option<String>,
    #[arg(long, conflicts_with = "instructions_file", required_unless_present = "instructions_file")]
    instructions: Option<String>,
    /// Read the instructions from a file
    #[arg(long, value_name = "PATH")]
    instructions_file: Option<PathBuf>,
    /// What the result must meet, as KEY=TEXT. Repeat it for more
    #[arg(long = "criterion", value_name = "KEY=TEXT", required = true)]
    criteria: Vec<String>,
}

#[derive(Subcommand)]
enum Files {
    /// Download one version. `awf tasks show` names the versions
    Download {
        version: String,
        /// Where to save it. A dash writes to standard output
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// Replace an existing file
        #[arg(long)]
        force: bool,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let machine_errors = cli.json && matches!(&cli.command, Some(Command::Template { .. }));
    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if machine_errors {
                let failure = match e.downcast_ref::<api::Refusal>() {
                    Some(reason) => json!({"reason":reason.reason, "detail":reason.detail, "remedy":reason.remedy}),
                    None => json!({"reason":"template_error", "detail":format!("{e:#}")}),
                };
                eprintln!("{failure}");
            } else {
                eprintln!("awf: {}", plain(&format!("{e:#}")));
            }
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    let server = api::server(&cli.server)?;
    let store = Store::open()?;
    let known = store.get(&server)?;
    let out = show::Out { json: cli.json };
    let command = match cli.command {
        Some(command) => command,
        None if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() && !cli.json => Command::Interactive,
        None => bail!("Choose a command. See `awf --help`"),
    };
    match &command {
        Command::Interactive => {
            ensure!(!cli.json, "Use --json with a command such as `awf --json teams`");
            return workspace::open(&store, &server, known, cli.workspace.as_deref()).await;
        }
        Command::Login { label } => return login(&store, &server, known, label.clone(), &out).await,
        Command::Logout => return logout(&store, &server, known).await,
        _ => {}
    }
    let session = known.context("Run `awf login` first")?;
    let client = Client::new(&server, Some(session.token.clone()))?;
    let me = client.get("/v1/me").await?;
    let places = memberships(&me)?;
    let named = cli.workspace.as_deref();
    match command {
        Command::Interactive | Command::Login { .. } | Command::Logout => unreachable!("handled above"),
        Command::Status => {
            let place = choose(&places, named.or(session.workspace.as_deref())).ok();
            let resources = match place {
                Some(p) if p.status == "active" => Some(client.get(&format!("/v1/workspaces/{}/resources", p.workspace_id)).await?),
                _ => None,
            };
            if out.json {
                return out.value(&json!({"me": me, "workspace_id": place.map(|p| &p.workspace_id), "resources": resources}));
            }
            show::status(&me, place.map(|p| p.workspace_name.as_str()), resources.as_ref());
        }
        Command::Workspaces { action: None | Some(Workspaces::List) } => {
            if out.json {
                return out.value(&me["memberships"]);
            }
            let current = choose(&places, named.or(session.workspace.as_deref())).ok().map(|p| &p.workspace_id);
            show::table(
                &["", "NAME", "ROLE", "STATUS", "ID"],
                places.iter().map(|p| {
                    let mark = if current == Some(&p.workspace_id) { "*" } else { "" };
                    vec![mark.into(), p.workspace_name.clone(), p.role.clone(), p.status.clone(), p.workspace_id.clone()]
                }),
            );
        }
        Command::Workspaces { action: Some(Workspaces::Use { workspace }) } => {
            let place = choose(&places, Some(&workspace))?;
            store.put(&server, Some(Session { workspace: Some(place.workspace_id.clone()), ..session }))?;
            println!("Commands now use {}", plain(&place.workspace_name));
        }
        command => {
            let place = choose(&places, named.or(session.workspace.as_deref()))?;
            let workspace = client.get(&format!("/v1/workspaces/{}", place.workspace_id)).await?;
            let core = workspace["core_workspace_id"].as_str().context("This workspace is still being prepared")?;
            if let Command::Template { action } = command {
                return template::run(&client, &id(core)?, workspace["account_id"].as_str(), action, &out).await;
            }
            work(&client, &place.workspace_id, core, command, &out).await?;
        }
    }
    Ok(())
}

async fn work(client: &Client, workspace: &str, core: &str, command: Command, out: &show::Out) -> Result<()> {
    match command {
        Command::Teams => {
            let teams = client.get(&format!("/core/v1/workspaces/{core}/teams")).await?;
            out.list(&teams, &[("NAME", "name"), ("STATUS", "status"), ("READY", "ready"), ("WAITING", "waiting"), ("ID", "id")])
        }
        Command::Agents => {
            let agents = client.get(&format!("/core/v1/workspaces/{core}/agents")).await?;
            out.list(&agents, &[("NAME", "name"), ("HARNESS", "harness"), ("MODEL", "model"), ("STATUS", "status"), ("ID", "id")])
        }
        Command::Nodes { models } => {
            let nodes = client.get(&format!("/core/v1/workspaces/{core}/nodes")).await?;
            if models && !out.json {
                show::models(&nodes);
                return Ok(());
            }
            out.list(&nodes, &[("NAME", "name"), ("STATUS", "status"), ("ONLINE", "online"), ("SESSIONS", "active_sessions"), ("ID", "id")])
        }
        Command::Runs { task } => {
            let mut path = format!("/v1/workspaces/{workspace}/runs?limit=50");
            if let Some(task) = task {
                path += &format!("&occurrence_id={}", id(&task)?);
            }
            let runs = client.get(&path).await?;
            out.list(
                &runs,
                &[
                    ("STARTED", "started_at"),
                    ("NODE", "node_name"),
                    ("HOST", "host"),
                    ("MODEL", "model"),
                    ("PAYER", "payer"),
                    ("END", "end_reason"),
                    ("TASK", "occurrence_id"),
                ],
            )
        }
        Command::Tasks { action } => tasks(client, core, action, out).await,
        Command::Files { action: Files::Download { version, output, force } } => download(client, id(&version)?, output, force).await,
        _ => unreachable!("handled by the caller"),
    }
}

async fn tasks(client: &Client, core: &str, action: Tasks, out: &show::Out) -> Result<()> {
    match action {
        Tasks::List { state, search, limit } => {
            let mut url = reqwest::Url::parse("http://local/")?;
            url.query_pairs_mut().append_pair("limit", &limit.to_string());
            for (key, value) in [("state", state), ("search", search)] {
                if let Some(value) = value {
                    url.query_pairs_mut().append_pair(key, &value);
                }
            }
            let query = url.query().unwrap_or_default();
            let page = client.get(&format!("/core/v1/workspaces/{core}/work?{query}")).await?;
            out.list(&page, &[("STATE", "state"), ("TITLE", "title"), ("AGENT", "agent_name"), ("UPDATED", "updated_at"), ("ID", "id")])
        }
        Tasks::Show { task } => {
            let shown = client.get(&format!("/core/v1/occurrences/{}", id(&task)?)).await?;
            if out.json {
                return out.value(&shown);
            }
            show::task(&shown);
            Ok(())
        }
        Tasks::Create(input) => {
            let teams = client.get(&format!("/core/v1/workspaces/{core}/teams")).await?;
            let team = find(&teams["items"], &input.team, "team")?;
            let seat = match &input.seat {
                Some(seat) => {
                    let team = client.get(&format!("/core/v1/teams/{team}")).await?;
                    Some(find(&team["seats"], seat, "position")?)
                }
                None => None,
            };
            let instructions = match (input.instructions, input.instructions_file) {
                (Some(text), _) => text,
                (None, Some(path)) => std::fs::read_to_string(&path).with_context(|| format!("Read {}", path.display()))?,
                (None, None) => bail!("Give the instructions"),
            };
            let criteria = input
                .criteria
                .iter()
                .map(|c| {
                    let (key, text) = c.split_once('=').with_context(|| format!("Write {c} as KEY=TEXT"))?;
                    Ok(json!({"key": key, "text": text, "judgment": "check"}))
                })
                .collect::<Result<Vec<_>>>()?;
            let mut body = json!({"title": input.title, "instructions": instructions, "criteria": criteria});
            if let Some(seat) = &seat {
                body["seat_id"] = seat.as_str().into();
            }
            let made = client.post(&format!("/core/v1/teams/{team}/tasks"), Some(&body)).await?;
            if out.json {
                return out.value(&made);
            }
            println!("Created {}", made["data"]["id"].as_str().unwrap_or_default());
            if seat.is_none() {
                println!("It waits until you assign it to a position in Cloud. Name one with --seat to start at once");
            }
            Ok(())
        }
        Tasks::Cancel { task, reason } => {
            let task = id(&task)?;
            let shown = client.get(&format!("/core/v1/occurrences/{task}")).await?;
            let body = json!({"expected_revision": shown["summary"]["revision"], "reason": reason});
            let done = client.post(&format!("/core/v1/occurrences/{task}/cancel"), Some(&body)).await?;
            if out.json {
                return out.value(&done);
            }
            println!("Cancelled {task}");
            Ok(())
        }
    }
}

#[derive(Deserialize)]
struct Place {
    workspace_id: String,
    workspace_name: String,
    role: String,
    status: String,
}

fn memberships(me: &Value) -> Result<Vec<Place>> {
    serde_json::from_value(me["memberships"].clone()).context("The answer was not readable. Update this program")
}

fn choose<'a>(places: &'a [Place], named: Option<&str>) -> Result<&'a Place> {
    let fits: Vec<_> = match named {
        Some(name) => places.iter().filter(|p| p.workspace_id == name || p.workspace_name == name).collect(),
        None => places.iter().collect(),
    };
    match (&fits[..], named) {
        ([one], _) => Ok(one),
        ([], None) => bail!("You have no workspace yet. Open AWF808 Cloud in the browser to create one"),
        ([], Some(name)) => bail!("You have no workspace {name}. `awf workspaces` lists yours"),
        (_, Some(name)) => bail!("Several workspaces have the name {name}. Use the ID"),
        (_, None) => bail!("Choose a workspace with `awf workspaces use NAME`"),
    }
}

fn find(items: &Value, named: &str, what: &str) -> Result<String> {
    let fits: Vec<_> = items.as_array().into_iter().flatten().filter(|i| i["id"] == named || i["name"] == named).collect();
    match &fits[..] {
        [one] => id(one["id"].as_str().unwrap_or_default()),
        [] => bail!("There is no {what} {named}"),
        _ => bail!("Several entries have the name {named}. Use the ID"),
    }
}

/// An identity becomes part of an address, so it must be one.
fn id(text: &str) -> Result<String> {
    Ok(uuid::Uuid::parse_str(text).with_context(|| format!("{text} is not an ID"))?.to_string())
}

#[derive(Deserialize)]
struct Started {
    code: String,
    poll_token: String,
    interval_seconds: u64,
}

async fn login(store: &Store, server: &str, known: Option<Session>, label: Option<String>, out: &show::Out) -> Result<()> {
    if let Some(session) = &known
        && Client::new(server, Some(session.token.clone()))?.get("/v1/me").await.is_ok()
    {
        println!("You are signed in as {}. Run `awf logout` first to change that", plain(&session.name));
        return Ok(());
    }
    let client = Client::new(server, None)?;
    let label = label.unwrap_or_else(|| {
        let name = rustix::system::uname().nodename().to_string_lossy().into_owned();
        if name.is_empty() { "Terminal".into() } else { name.chars().take(60).collect() }
    });
    let started = client.post("/v1/client-sign-ins", Some(&json!({"label": label}))).await?;
    let started: Started = serde_json::from_value(started).context("The answer was not readable. Update this program")?;
    let address = format!("{server}/terminal");
    if out.json {
        eprintln!("{}", json!({"open": address, "code": started.code}));
    } else {
        eprintln!("Open {address} in your browser and enter this code:\n\n    {}\n", plain(&started.code));
        eprintln!("Approve it only if you started this sign-in yourself. Waiting ...");
    }
    let body = json!({"poll_token": started.poll_token});
    loop {
        tokio::time::sleep(Duration::from_secs(started.interval_seconds.clamp(1, 30))).await;
        let answer = client.post("/v1/client-sign-ins/collect", Some(&body)).await?;
        match answer["status"].as_str() {
            Some("pending") => {}
            Some("approved") => {
                let text = |v: &Value| v.as_str().map(str::to_owned).unwrap_or_default();
                let mut session = Session {
                    token: text(&answer["token"]),
                    name: text(&answer["user"]["display_name"]),
                    expires_at: text(&answer["expires_at"]),
                    workspace: None,
                };
                ensure!(!session.token.is_empty(), "The answer was not readable. Update this program");
                store.put(server, Some(session.clone()))?;
                let client = Client::new(server, Some(session.token.clone()))?;
                let places = memberships(&client.get("/v1/me").await?)?;
                session.workspace = choose(&places, None).ok().map(|p| p.workspace_id.clone());
                store.put(server, Some(session.clone()))?;
                eprintln!("Signed in as {}", plain(&session.name));
                if session.workspace.is_none() && places.len() > 1 {
                    eprintln!("Choose a workspace with `awf workspaces use NAME`");
                }
                return Ok(());
            }
            Some("refused") => bail!("The sign-in was refused in the browser"),
            _ => bail!("The code has ended. Run `awf login` again"),
        }
    }
}

async fn logout(store: &Store, server: &str, known: Option<Session>) -> Result<()> {
    let Some(session) = known else {
        println!("You are not signed in");
        return Ok(());
    };
    let ended = Client::new(server, Some(session.token))?.post("/v1/auth/sign-out", None).await;
    // The local copy goes in every case.
    store.put(server, None)?;
    match ended {
        Ok(_) => println!("Signed out"),
        Err(e) => bail!(
            "Removed the sign-in from this computer, but AWF808 Cloud did not confirm its end. \
             End it under Terminals in the browser. {e:#}"
        ),
    }
    Ok(())
}

async fn download(client: &Client, version: String, output: Option<PathBuf>, force: bool) -> Result<()> {
    let known = client.get(&format!("/core/v1/artifact-versions/{version}")).await?;
    ensure!(known["id"] == version, "The service returned a different file version");
    let expected = known["digest"].as_str().context("This version has no digest")?.to_owned();
    let name = known["name"].as_str().and_then(|n| Path::new(n).file_name()).map(PathBuf::from);
    let to_terminal = output.as_deref() == Some(Path::new("-"));
    let target = match output {
        Some(path) if path.is_dir() => path.join(name.context("Name the file with --output")?),
        Some(path) => path,
        None => name.context("Name the file with --output")?,
    };
    ensure!(to_terminal || force || !target.exists(), "{} exists. Use --force to replace it", target.display());
    let folder = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut draft = if to_terminal { tempfile::NamedTempFile::new()? } else { tempfile::NamedTempFile::new_in(folder)? };
    let mut answer = client.open(&format!("/core/v1/artifact-versions/{version}/content")).await?;
    let mut digest = Sha256::new();
    while let Some(part) = answer.chunk().await.context("The download broke off. Try again")? {
        digest.update(&part);
        draft.write_all(&part)?;
    }
    let got: String = digest.finalize().iter().map(|b| format!("{b:02x}")).collect();
    ensure!(got == expected, "The file does not match its digest. Nothing was saved");
    if to_terminal {
        std::io::copy(&mut draft.reopen()?, &mut std::io::stdout().lock())?;
        return Ok(());
    }
    if force {
        draft.persist(&target)?;
    } else {
        draft.persist_noclobber(&target)?;
    }
    eprintln!("Saved {}", target.display());
    Ok(())
}
