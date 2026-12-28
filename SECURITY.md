# Security

## Report a problem

Please don't open a public issue. Use [**Report a vulnerability**](../../security/advisories/new) on the Security tab, which only the maintainer can see. Include your CodePad version, your operating system and the steps to reproduce it.

Fixes go into the latest release. Older versions aren't patched.

## What to report

CodePad's job is to run commands, so please report anything that makes it run one you didn't choose. For example:

- An imported project that launches, runs Git or opens in a tool before you review and save it.
- A project name, folder name or imported library that makes CodePad run something other than the command it shows.
- Environment variables from a launch profile showing up in process listings, or in logs when the program didn't print them.

## Known limits

These are how CodePad works today, not vulnerabilities:

- **No sandbox.** Launched programs have the same access to your computer as you do. Only add projects you trust.
- **Git runs each repository's own config**, such as filters and `core.sshCommand`, when CodePad checks its status.
- **Plain text.** Your library, history, logs and exported backups aren't encrypted, including environment variables. Logs hold everything a background program prints and every line you send it from Activity, so clear the history if one contains a secret. On macOS and Linux, only your account can read the library, history and logs, but an exported backup gets the usual permissions of the folder you save it in.
- **Arguments are visible.** Other programs can read a running program's command line, so don't put secrets in **Arguments**.
- **Unsigned downloads.** Compare yours with `SHA256SUMS.txt` on the release page.
