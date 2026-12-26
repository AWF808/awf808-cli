# AWF808 CLI

`awf` is an optional terminal client for [AWF808 Cloud](https://app.awf808.com).
With it you manage your own workspace and inspect the work of your agents. You
can do all of this in the browser too. The CLI runs no tasks and starts no
server. To run tasks on your own computer install the AWF808 Runtime.

## Install

Use Linux x64 or arm64, including Linux inside WSL 2 on Windows, or a Mac with
Apple silicon. Intel Macs and native Windows are unsupported.

**The Mac program is a Terminal beta.** It has no Developer ID signature, and
Apple has not notarized it. The installer compares it with a checksum. That
shows that the download is complete, and it does not prove who made it.
Install it only if you accept this. Leave the protections of macOS as they are.

On Linux, inside WSL 2 or in Terminal on a Mac, run these commands in a new folder.

```sh
curl -fsSLO https://app.awf808.com/download/awf-cli/install.sh
sh install.sh
export PATH="$HOME/.local/bin:$PATH"
awf --version
```

The installer puts `awf` into `~/.local/bin` and checks it against the digest
in the installer. It needs no administrator. Download the current installer and run
`sh install.sh --check` to compare the installed version with the one offered.
Run `sh install.sh` to update in place. The installer leaves the login session
and selected workspace alone. If another package manager installed the CLI,
use that manager to upgrade it. To remove the program, run `awf logout` and then `sh install.sh --uninstall`.

## Use

Run `awf` in a terminal. On your first visit, approve the sign-in in your
browser and choose a workspace. Your next visit opens its overview. Type a
shortcut and press Enter. Use **t** to inspect a team, **w** to switch your
saved workspace, **r** to refresh, **?** for help and **q** to leave. The
same controls work as `/teams`, `/workspaces`, `/refresh`, `/help` and
`/quit`. You can also start this line-based view with `awf interactive`.
Navigation requires neither Runtime nor a model account. For scripts, choose
an explicit command like `awf --json teams`.

```sh
awf login                      # approve this computer in the browser
awf status                     # person, plan and what work waits for
awf workspaces use "Orders"    # choose a workspace
awf nodes --models             # ready harnesses and models on connected nodes
awf agents                     # the harness and model configured for each agent
awf tasks list --state done
awf tasks show TASK_ID         # result, evidence and file versions
awf files download VERSION_ID
awf tasks create "Total" --team "Orders" --seat "Clerk" \
  --instructions "Add 4, 7 and 6" --criterion total="total.txt with the total"
awf runs TASK_ID               # node, model and payer of each attempt
awf logout
```

`awf --help` lists everything. Add `--json` for output that a program reads.

Compare `awf nodes --models` with `awf agents` when work waits. A model
belongs to a particular harness. Choose the matching pair in Workforce.
For OpenCode and Hermes, keep the complete `provider/model` ID.
Availability also depends on which teams may use the node. Use
`awf --json nodes` for the full node reports, including unavailable harnesses.

`awf login` shows a code. Type it into the page that it names, while you are
signed in there, and approve it. The sign-in lasts 30 days. It is stored in
`~/.config/awf808/sessions.json`, which only you can read. End it with
`awf logout`, or in the browser under Terminals if you lost the computer.
The service checks your permissions for each command. A terminal never
receives operator rights, and it is no execution node.

### Create a task without remembering flags

In `awf`, type `/new`. Choose the team and a position, or leave the task
unassigned. Give a title, instructions and one or more success criteria such
as `total=Save the sum in total.txt`. Press Enter after the last criterion.
Review the assignment, execution location and account. Enter a field name to
edit it. Only `create` submits the task. Press Enter instead to discard it.
Check the returned task ID on your team board or with `awf tasks show ID`.

### Review Needs Input

Type `/inbox`, choose a request and inspect its consequences and evidence.
Use the printed file command to download supporting versions. If you may
respond, type `answer` or `defer` and confirm the choice. An approval or a
choice that stops work requires its own confirmation word. The terminal
rechecks the current record before submitting. If a teammate has answered,
you see the recorded answer and delivery status instead of answering twice.
To check delivery again later, use `/receipt REQUEST_ID`.

### Follow work and download evidence

Type `/follow` to pick a recent task, or `/follow TASK_ID` to reopen it from
another terminal. The screen checks for changes every three seconds. It
shows the recorded attempts, progress and evidence. Account details come
from the last 200 runs for this task. Press **d** and Enter to save an exact
version under a new filename. The CLI checks its identity and digest before
saving. Press Enter to stop watching. Work continues when you disconnect.

### Ask an existing manager to propose assignments

Type `/delegate` and choose the team and a staffed manager position. Use a
manager without task creation or handoff rights. The manager retains its
existing permissions and tools. For example, request “Draft a work plan
and arrange a separate review.” Type `plan` to start a planning task using
that manager’s model. This can consume model allowance. The CLI does not
enable a provider or change the team’s permissions.

Use `/proposal ID` with the resulting task ID after it finishes. Review the
team, instructions, success criterion, positions and account. Enter a task
number to change its position. Unknown positions are left unassigned.
Type `submit` once to accept all drafts. Each is committed separately. If
interrupted, open the same proposal and repeat the same choices to recover
without creating duplicates. Start a new plan for intentionally new work.

If no manager or model is available or the plan is unreadable, `/new`
still works without inference.

## Portable templates

Run these commands after signing in and choosing an active workspace. An
administrator can inspect a file, an author directory, a ZIP package, a
public GitHub URL or a catalog release. Validation sends the source to
your workspace. Keep credentials and private material out of the package.

```sh
awf template validate reviewer.yaml
awf template preview reviewer.yaml --name "Independent reviewer"
awf template import reviewer.yaml
awf template import awf808/grace@1.1.0
awf template test grace
awf template evaluate grace
awf template reports grace --json
awf template export grace
awf template export grace --output grace.zip
```

A directory must contain `template.yaml` at its root. Review everything
in the directory before uploading it. Links, hidden files and unrelated
folders are refused. Use `-` with validate or preview to read YAML from a
pipe. Use `--input KEY=VALUE` once per nonsecret field. For a GitHub source,
check the resolved revision shown in the preview.

**Import** asks for confirmation at a terminal. To automate it, use
`awf template preview SOURCE --json`. Check the destination, digest,
configuration, changes, conflicts and missing inputs. After review, run
`awf template import --confirm PREVIEW_ID` with the complete `preview_id`,
or `awf template cancel PREVIEW_ID` to discard the snapshot. Confirmations
use the reviewed snapshot without reopening the file or GitHub link.
Repeat the same confirmation after a dropped reply. Preview any edit again.

A Workspace template creates a new workspace in the selected workspace's
account. The account owner can finish interrupted setup in Cloud.
For the other kinds, review and assign seats, publish standalone skills or
grant access separately. Use a resource ID if a name could mean several items.

**Test** checks the installed configuration. **Evaluate** inspects recorded
fixture responses. Both prompt for separate consent. In scripts,
`--confirm-fixtures` explicitly approves only these checks. No worker,
provider or paid inference is used. A passing fixture result says nothing
about live model performance or independent verification.

**Export** shows the manifest. When files are referenced, save the complete
ZIP with `--output`. An existing file is never replaced. Review your
configuration before sharing. An export carries no verification status.

For template commands, `--json` writes a successful service result to stdout.
Service and input errors go to stderr as JSON. A failed, unproven or
untested check prints the report and exits 1. A successful command exits 0.
Invalid command syntax uses the standard help text and exits 2.

## Solve problems

| Message | What to do |
| --- | --- |
| `Run awf login first` or `not signed in any more` | Sign in again. The session ended or was withdrawn. |
| `Could not reach AWF808 Cloud` | Check the connection. Behind a proxy set `HTTPS_PROXY`. |
| `Choose a workspace` | Run `awf workspaces`, then `awf workspaces use NAME`. |
| `The answer was not readable` | Upgrade the CLI. |
| `Other users can read ...` | Run `chmod 600` on the named file, then sign out and in again. |

## Versions

| CLI | AWF808 Cloud interface |
| --- | --- |
| 0.1 | 1.x |

Cloud adds to interface 1 without breaking it. Before a new major version
starts, both are served for a time and the release notes say for how long.

## Build from source

Install Rust 1.90. No account and no other AWF808 software is needed.

```sh
cargo test --locked
cargo build --locked --release
```

The tests use a synthetic service on this computer.

## Report an issue

Use the Issues tab of the AWF808 CLI repository. Include your OS, processor,
`awf --version`, a small example and the expected result. Remove sign-in
codes, personal details and workspace data. We regenerate this repository from
reviewed source at each release and are deferring outside pull requests.

## License

Copyright 2026 808 Atoms LLC. Licensed under the [Apache License, Version 2.0](LICENSE).
See [NOTICE](NOTICE) and [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). The license
covers this client. It grants no access to AWF808 Cloud and no right to its name.
