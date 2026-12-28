//! Which way a picture or a pull request's own file (an artifact's page) goes up, and in what order.

use anyhow::Result;

use super::protocol::{Hello, Kind, Refused};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The adapter attaches it to the pull request, as the host's own page does.
    Attach,
    /// The adapter puts it up as it puts a picture up: an adapter that keeps any file.
    Put,
    /// The repository's Downloads, through the connection's token: everyone who can read the
    /// repository reads it (`goes::puts_in_downloads`).
    Downloads,
}

/// The ways to try, in order: what the adapter says it does, then Downloads where it is on.
/// `adapter` is the adapter's `hello`, or none where the connection has no adapter.
fn ways(adapter: Option<&Hello>, downloads: bool) -> Vec<Way> {
    let mut out = Vec::new();
    if let Some(h) = adapter {
        out.extend(h.can("attach").then_some(Way::Attach));
        out.extend(h.can("put").then_some(Way::Put));
    }
    if downloads {
        out.push(Way::Downloads);
    }
    out
}

/// The address from the first way that takes the file. `adapter` is the adapter's answer to
/// `hello`, none where the connection has none: a failed `hello` (a closed browser) stops before
/// any way is tried, so the file never goes somewhere wider because the adapter was not there. `downloads` says
/// why nothing goes there, where nothing does.
pub fn send(
    adapter: Option<Result<Hello>>,
    downloads: Result<(), String>,
    put: impl FnMut(Way) -> Result<String>,
) -> Result<String> {
    let hello = adapter.transpose().map_err(|e| match Refused::about_the_file(&e) {
        true => {
            Refused::new(Kind::Other, format!("the artifact adapter did not say what it does: {e:#}")).into()
        }
        false => e,
    })?;
    first_taken(&ways(hello.as_ref(), downloads.is_ok()), downloads.err(), put)
}

/// The address from the first of `ways` that takes the file. A way that refuses the file itself
/// (`Refused::about_the_file`) hands it to the next; any other failure stops, and no later way is
/// tried. When none takes it, a refusal about the file that says why each did not, and `unless` last.
fn first_taken(
    ways: &[Way],
    unless: Option<String>,
    mut put: impl FnMut(Way) -> Result<String>,
) -> Result<String> {
    let mut why = Vec::new();
    for &w in ways {
        match put(w) {
            Ok(href) => return Ok(href),
            Err(e) if Refused::about_the_file(&e) => why.push(format!("{e:#}")),
            Err(e) => return Err(e),
        }
    }
    why.extend(unless);
    Err(Refused::new(Kind::Unsupported, why.join("; ")).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_hello_is_not_about_the_file_and_nothing_to_try_is() {
        for kind in [Kind::Unreachable, Kind::Unsupported] {
            let e = send(Some(Err(Refused::new(kind, "no").into())), Ok(()), |_| unreachable!()).unwrap_err();
            assert!(!Refused::about_the_file(&e), "a failed hello is never passed on: {kind:?}");
        }
        let e = first_taken(&[], Some("it is off".into()), |_| unreachable!()).unwrap_err();
        assert!(Refused::about_the_file(&e), "nothing to try reads as text will do");
        assert_eq!(e.to_string(), "it is off");
    }
}
