# Where pictures go (Settings › Artifacts and `artifact storage setup`)

On Bitbucket pictures and artifacts go to the repository's Downloads. For another place a person copies a prompt from
Settings, under Artifacts, and their agent sets up, changes or takes away the program that uploads them. Proven against a local S3 stand-in, with no account.

## Sub-features

- `page`: Settings › Artifacts: one row per connection with its tick for Downloads, Copy setup prompt or New token, what the agent does.
- `first-run`: the line under the list of repositories, its card (`first-run.md`), and the same row on the connection's page.
- `nowhere`: a comment's picture button says why nothing takes a picture and has the button that helps.
- `downloads`: `artifact storage downloads NAME on|off`, `artifact storage` (`status`) says where files go.
- `steps`: `artifact storage setup NAME`, the text of `skills/murdock-artifact-adapter/SKILL.md` with the names filled in.
- `set`, `clear`: each prints a plan (exit 3) and runs with its code.
- `upload`: `artifact storage put FILE --connection NAME`, then `pr 1 attach FILE CAPTION` shows it in a pull request.

## How to get to it (user POV)

- Settings › Artifacts › Copy prompt, pasted into any coding agent.

## Driving it with vm

Preconditions: baseline, a connection (`printf 'made-up\n' > W/tok`, then `$V cli add -- auth add bitbucket --name work
--email a@example.invalid --dir '~/code' --workspace acme --token-file W/tok`, W the world), and the window
up. `MURDOCK_FAKE_DOWNLOADS` on `$V up` and `$V cli` has the fake host refuse: `free` (every workspace is on the Free
plan), `free:acme,beta`, or `scope` (the token lacks `write:repository`).

The stand-in: in a virtual environment in your scratchpad, `pip install 'moto[server]' awscli`, make a certificate with
`openssl req -x509 -newkey rsa:2048 -nodes -keyout key.pem -out cert.pem -subj /CN=127.0.0.1 -addext
subjectAltName=IP:127.0.0.1`, and run `moto_server -H 127.0.0.1 -p 5199 -c cert.pem -k key.pem`. In the world, a profile in
`~/.aws/config` has `endpoint_url = https://127.0.0.1:5199` and `ca_bundle = …/cert.pem`, and made-up keys.

| Action | Command | Observe |
|---|---|---|
| Page | `$V open murdock://settings/artifacts; $V press "Copy setup prompt for work"` | a check mark on the button, and a toast |
| Steps | `$V cli storage-setup -- artifact storage setup work` | "go to the repository's Downloads", the program's path, the steps |
| Write it | the program of the steps, its five lines filled in, at the path `setup` printed | |
| Plan, set | `$V cli storage-set -- artifact storage set work '~/.config/murdock/artifacts/work'`, then with the `--yes=CODE` | exit 3, then "Set." |
| Upload | `$V cli storage-put -- artifact storage put FILE --connection work` | an `https://` address |
| In a pull request | `$V cli storage-attach -- pr 1 attach FILE "After"`; delete the world's `~/.cache/murdock/pictures`; `$V down`, up, open | the picture, read back from the bucket |
| Take away | `$V cli storage-clear -- artifact storage clear work`, then with its code | "Taken away.", no `artifacts` line, no program |
| Downloads | `$V cli dl -- artifact storage put FILE --connection work`; `$V cli dl-off -- artifact storage downloads work off`; put again | a `bitbucket.org/…/downloads/` address; then refused, with why |
| Nowhere | `MURDOCK_FAKE_DOWNLOADS=scope $V up`, a comment's picture button | the scope that is missing, and **New token** |
| Bad cases | no `aws`, a wrong bucket, a private bucket, `artifact storage setup gone`, a GitLab connection, a bare `--yes` | plain words, nothing changed |

## Gotchas

- Over plain `http` the pull request shows a link: the app reads back `https://` addresses only.
- The app uses an earlier address again for the same bytes, so take a new picture after emptying the bucket.
- moto with sign-in checks on (`/moto-api/reset-auth`) fails on a read with no sign-in; turn them on only for "not allowed to upload".
