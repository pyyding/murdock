use anyhow::{Context as _, Result, bail};
use murdock_core::artifact_files::browser;
use murdock_core::brand::CLI;

use super::assets::storage_cmd;

pub(super) fn browser_cmd(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("install") => {
            let exe = murdock_core::brand::program().context("finding this binary")?;
            let from = args
                .get(1)
                .map(std::path::PathBuf::from)
                .with_context(|| format!("usage: {CLI} browser install DIR, a checkout of the extension"))?;
            let done = browser::install(&exe, &from)?;
            if done.hosts.is_empty() {
                bail!("no Chromium-family browser found to install the host into");
            }
            for h in &done.hosts {
                println!("host     {}", h.display());
            }
            println!("runs     {}", exe.display());
            println!("extension {}", done.extension.display());
            println!(
                "\nOnce, in the browser: open chrome://extensions, turn on Developer mode, \
                 Load unpacked, and pick the extension folder above. Then `{CLI} browser link`."
            );
            if browser::reload().is_ok() {
                println!("(the extension was already loaded and has read the new files)");
            }
        }
        Some("link") => {
            let who = browser::whoami()?;
            let cfg = murdock_core::config::Config::load()?;
            let mut matched = None;
            for c in cfg.connections_for(murdock_core::forge::ProviderKind::Bitbucket) {
                let (Some(email), Some(token)) = (c.auth.email.as_deref(), c.auth.token.as_deref()) else {
                    continue;
                };
                if browser::token_account(email, token).as_deref() == Some(who.id.as_str()) {
                    if !browser::takes_browser(c.artifacts.as_ref()) {
                        bail!(
                            "the connection `{}` names another artifact adapter in its `artifacts`",
                            c.id()
                        );
                    }
                    matched = Some(c.id());
                    break;
                }
            }
            let name = who.label().to_string();
            let Some(connection) = matched else {
                bail!(
                    "the browser is signed in to Bitbucket as {name}, and no Bitbucket connection's token is that account"
                );
            };
            browser::save_link(&browser::Link { connection: connection.clone(), account: who })?;
            println!("linked: the browser, signed in as {name}, stands in for the connection `{connection}`");
        }
        Some("status") | None => {
            match browser::linked() {
                Some(l) => println!("linked to `{}` as {}", l.connection, l.account.label()),
                None => println!("not linked"),
            }
            match browser::whoami() {
                Ok(a) => println!("browser: running, signed in as {}", a.label()),
                Err(e) => println!("browser: {e:#}"),
            }
        }
        Some("reload") => {
            browser::reload()?;
            println!("the extension is reading its files again");
        }
        Some("fetch") => return storage_cmd(args),
        _ => bail!("usage: {CLI} browser install DIR | link | status | reload | fetch URL"),
    }
    Ok(())
}
