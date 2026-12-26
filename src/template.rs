//! Personal templates use the same private, reviewed changes as the browser.
mod source;

use crate::{
    api::{Client, plain},
    show::Out,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::{Args, Subcommand};
use serde_json::{Map, Value, json};
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

#[derive(Subcommand)]
pub enum Action {
    /// Parse a source and check references without staging an import
    Validate(Input),
    /// Prepare a private snapshot and show its exact preview ID
    Preview(Input),
    /// Review a source interactively, or confirm one exact preview
    Import {
        /// File, directory, public GitHub URL or catalog ID
        #[arg(required_unless_present = "confirm", conflicts_with = "confirm")]
        source: Option<String>,
        #[command(flatten)]
        edit: Edit,
        /// Confirm this exact preview, without fetching the source again
        #[arg(long, value_name = "PREVIEW_ID", conflicts_with_all = ["name", "input"])]
        confirm: Option<String>,
    },
    /// Discard a staged preview
    Cancel { preview_id: String },
    /// Check the installed configuration against its declared tests
    Test(Check),
    /// Check fixture responses, without running a model or spending money
    Evaluate(Check),
    /// View private test and evaluation history
    Reports { target: String },
    /// Inspect or save an editable template for another workspace
    Export {
        /// Name, portable ID or resource ID
        target: String,
        /// Save to a new file. Use a dash for a pipe
        #[arg(short, long, conflicts_with = "json")]
        output: Option<PathBuf>,
    },
}

#[derive(Args)]
pub struct Check {
    /// Name, portable ID or resource ID
    target: String,
    /// Consent only to deterministic fixture checks with no provider calls
    #[arg(long)]
    confirm_fixtures: bool,
}

#[derive(Args)]
pub struct Input {
    /// YAML file, dash for stdin, directory, ZIP, public GitHub URL or catalog ID
    source: String,
    #[command(flatten)]
    edit: Edit,
}

#[derive(Args)]
pub struct Edit {
    /// Give this copy a different name
    #[arg(long)]
    name: Option<String>,
    /// Fill in a nonsecret input. Repeat for each field
    #[arg(long, value_name = "KEY=VALUE")]
    input: Vec<String>,
}

impl Input {
    fn body(self) -> Result<Value> {
        let mut body = source::load(&self.source)?;
        if let Some(name) = self.edit.name {
            body["name"] = name.into();
        }
        let mut inputs = Map::new();
        for pair in self.edit.input {
            let (key, value) = pair.split_once('=').context("Use --input KEY=VALUE")?;
            ensure!(!key.is_empty() && inputs.insert(key.into(), value.into()).is_none(), "Give each input key once");
        }
        if !inputs.is_empty() {
            body["inputs"] = inputs.into();
        }
        Ok(body)
    }
}

struct Destination<'a> {
    client: &'a Client,
    workspace: &'a str,
    account: Option<&'a str>,
}

impl Destination<'_> {
    async fn send(&self, action: &str, body: Value) -> Result<Value> {
        let path = format!("/core/v1/workspaces/{}/templates/{action}", self.workspace);
        let mut response = self.client.post(&path, Some(&body)).await?;
        let result = response["data"].take();
        ensure!(result["workspace_id"] == self.workspace, "The reply does not match this workspace");
        Ok(result)
    }

    fn account_id(&self) -> Result<String> {
        crate::id(self.account.context("Choose a workspace in your own account")?)
    }

    // A hosted workspace is a separate account-level action. Keep the
    // account's confirmation reference and the source snapshot together.
    async fn preview(&self, input: Input) -> Result<Value> {
        let mut result = self.send("preview", input.body()?).await?;
        if result["kind"] == "Workspace" && clear(&result) {
            let account = self.account_id()?;
            let path = format!("/v1/accounts/{account}/workspace-templates/portable");
            let staged = crate::id(result["preview_id"].as_str().context("Missing workspace preview")?)?;
            let body = json!({"source_workspace_id":self.workspace, "preview_id":staged});
            let mut plan = self.client.post(&path, Some(&body)).await?["data"].take();
            ensure!(
                plan["source_workspace_id"] == self.workspace
                    && plan["portable_preview_id"] == staged
                    && plan["account_id"] == account
                    && plan["digest"].is_string()
                    && plan["digest"] == result["digest"],
                "Check the destination and review a fresh workspace preview"
            );
            let id = plan["preview_id"].as_str().context("Missing account confirmation")?;
            result["preview_id"] = format!("workspace/{}/{staged}/{id}", self.workspace).into();
            result["account_name"] = plan["account_name"].take();
            result["account_id"] = account.into();
            result["workspace_plan"] = plan;
        }
        Ok(result)
    }

    fn hosted<'a>(&self, preview: &'a str) -> Result<Option<(&'a str, &'a str)>> {
        let Some(encoded) = preview.strip_prefix("workspace/") else { return Ok(None) };
        let (source, rest) = encoded.split_once('/').context("Use the complete preview ID")?;
        let (staged, id) = rest.split_once('/').context("Use the complete preview ID")?;
        ensure!(source == self.workspace, "Select the workspace where this preview was made");
        crate::id(staged)?;
        ensure!(!id.is_empty() && id.len() <= 160 && id.bytes().all(|b| b.is_ascii_graphic()), "Use the complete preview ID");
        Ok(Some((staged, id)))
    }

    async fn cancel(&self, preview: &str) -> Result<Value> {
        let staged = self.hosted(preview)?.map_or(preview, |(staged, _)| staged);
        self.send("cancel", json!({"preview_id":staged})).await
    }

    async fn confirm(&self, preview: &str) -> Result<Value> {
        if let Some((_, hosted)) = self.hosted(preview)? {
            let account = self.account_id()?;
            let path = format!("/v1/accounts/{account}/workspace-templates");
            let response = self.client.identified(&path, Some(&json!({"preview_id":hosted})), &format!("confirm:{hosted}")).await?;
            let workspace = &response["data"];
            ensure!(workspace["account_id"] == account && workspace["id"].is_string(), "Check the workspace in your Cloud account");
            return Ok(json!({"kind":"Workspace","workspace_id":workspace["id"],"name":workspace["name"],"account_id":account,
                "provisioning":workspace,"requirements":["Check setup in your Cloud account and resume there if a step is pending."]}));
        }

        let result = self.send("import", json!({"preview_id":preview,"confirm":true})).await?;
        ensure!(result["applied"] == true && result["resource_id"].is_string(), "The service did not confirm installation. Check the workspace");
        Ok(result)
    }
}

fn clear(result: &Value) -> bool {
    ["conflicts", "missing_inputs"].iter().all(|key| result[*key].as_array().is_some_and(Vec::is_empty))
}

fn ask(prompt: &str) -> Result<bool> {
    ensure!(io::stdin().is_terminal() && io::stdout().is_terminal() && io::stderr().is_terminal(), "Confirmation requires a terminal");
    eprint!("{prompt} [y/N] ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim().to_ascii_lowercase().as_str(), "yes" | "y"))
}

fn show(result: &Value, out: &Out) -> Result<()> {
    if out.json {
        return out.value(result);
    }
    for (label, key) in [
        ("Account", "account_name"),
        ("Account ID", "account_id"),
        ("Workspace", "workspace_id"),
        ("Template", "template_id"),
        ("Version", "version"),
        ("Kind", "kind"),
        ("Name", "name"),
        ("Source", "source"),
        ("Digest", "digest"),
        ("Preview", "preview_id"),
        ("Resource", "resource_id"),
    ] {
        if let Some(value) = result[key].as_str().filter(|item| !item.is_empty()) {
            println!("{label:<12}{}", plain(value).replace(['\n', '\t'], " "));
        }
    }
    if result["modified"] == true {
        println!("Modified");
    }
    for (label, key) in [
        ("Create", "created"),
        ("Reuse", "reused"),
        ("Conflict", "conflicts"),
        ("Missing", "missing_inputs"),
        ("Required", "requirements"),
        ("Input", "inputs"),
    ] {
        for item in result[key].as_array().into_iter().flatten() {
            println!("{label:<12}{}", plain(&item.as_str().map_or_else(|| item.to_string(), str::to_owned)));
        }
    }
    if let Some(plan) = result["workspace_plan"]["included"].as_array() {
        println!("New workspace in the selected account");
        for line in plan.iter().filter_map(Value::as_str) {
            println!("  {}", plain(line));
        }
    }
    if !result["report"].is_null() {
        out.value(&result["report"])?;
    }
    Ok(())
}

fn export(result: &Value, path: Option<PathBuf>, out: &Out) -> Result<()> {
    if out.json {
        return out.value(result);
    }
    let manifest = result["yaml"].as_str().filter(|s| !s.is_empty()).context("The export has no manifest")?;
    let package = result["zip_base64"].as_str().filter(|s| !s.is_empty());
    let Some(path) = path else {
        if package.is_some() {
            eprintln!("Manifest preview only. Save the whole package with --output template.zip");
        }
        print!("{}", plain(manifest));
        return Ok(());
    };
    let bytes = match package {
        Some(package) => STANDARD.decode(package).context("Unreadable package")?,
        None => manifest.as_bytes().to_vec(),
    };
    if path == Path::new("-") {
        ensure!(!io::stdout().is_terminal(), "Pipe the export into a file or choose --output FILE");
        io::stdout().lock().write_all(&bytes)?;
    } else {
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut copy = tempfile::NamedTempFile::new_in(folder)?;
        copy.write_all(&bytes)?;
        copy.persist_noclobber(&path).context("Choose a new writable file")?;
        eprintln!("Saved {} as {}", if package.is_some() { "ZIP" } else { "YAML" }, plain(&path.display().to_string()));
    }
    Ok(())
}

pub async fn run(client: &Client, workspace: &str, account: Option<&str>, action: Action, out: &Out) -> Result<()> {
    let api = Destination { client, workspace, account };
    let result = match action {
        Action::Validate(input) => api.send("validate", input.body()?).await?,
        Action::Preview(input) => api.preview(input).await?,
        Action::Import { confirm: Some(id), .. } => api.confirm(&id).await?,
        Action::Import { source: Some(source), edit, .. } => {
            ensure!(
                !out.json && io::stdin().is_terminal() && io::stdout().is_terminal() && source != "-",
                "Use template preview SOURCE --json, review it, then template import --confirm PREVIEW_ID"
            );
            let preview = api.preview(Input { source, edit }).await?;
            show(&preview, out)?;
            let id = preview["preview_id"].as_str().context("No confirmation identity was returned")?;
            ensure!(clear(&preview), "Resolve the listed issues before importing");
            println!("No work, assignments, connections or grants will start.");
            if !ask("Confirm this import?")? {
                api.cancel(id).await?;
                println!("Cancelled");
                return Ok(());
            }
            api.confirm(id).await?
        }
        Action::Import { .. } => bail!("Supply a source or --confirm PREVIEW_ID"),
        Action::Cancel { preview_id } => api.cancel(&preview_id).await?,
        Action::Test(ref checks) | Action::Evaluate(ref checks) => {
            let mode = if matches!(action, Action::Test(_)) { "test" } else { "evaluate" };
            if !checks.confirm_fixtures {
                ensure!(!out.json && io::stdin().is_terminal(), "Review the configuration, then pass --confirm-fixtures to run offline checks");
                println!("Private fixture checks for {} in {workspace}. No node, harness, model, payer or provider usage.", plain(&checks.target));
                println!("All declared repetitions use recorded responses. These checks cannot establish live performance or verification.");
                if !ask("Run these checks?")? {
                    println!("Cancelled");
                    return Ok(());
                }
            }
            api.send(mode, json!({"target":checks.target,"confirm":true})).await?
        }
        Action::Reports { target } => api.send("reports", json!({"target":target})).await?,
        Action::Export { target, output } => return export(&api.send("export", json!({"target":target})).await?, output, out),
    };
    show(&result, out)?;
    if matches!(result.pointer("/report/status").and_then(Value::as_str), Some("failed" | "not_proven" | "untested")) {
        bail!("The report does not establish a pass. Inspect the recorded checks");
    }
    Ok(())
}
