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
in the installer. It needs no administrator. To upgrade, download and run it
again. To remove the program, run `awf logout` and then `sh install.sh --uninstall`.

## Use

```sh
awf login                      # approve this computer in the browser
awf status                     # person, plan and what work waits for
awf workspaces use "Orders"    # choose a workspace
awf tasks list --state done
awf tasks show TASK_ID         # result, evidence and file versions
awf files download VERSION_ID
awf tasks create "Total" --team "Orders" --seat "Clerk" \
  --instructions "Add 4, 7 and 6" --criterion total="total.txt with the total"
awf runs TASK_ID               # node, model and payer of each attempt
awf logout
```

`awf --help` lists everything. Add `--json` for output that a program reads.

`awf login` shows a code. Type it into the page that it names, while you are
signed in there, and approve it. The sign-in lasts 30 days. It is stored in
`~/.config/awf808/sessions.json`, which only you can read. End it with
`awf logout`, or in the browser under Terminals if you lost the computer.
The service checks your permissions for each command. A terminal never
receives operator rights, and it is no execution node.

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
