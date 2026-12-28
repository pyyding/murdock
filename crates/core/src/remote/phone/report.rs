use super::no;
use super::wire::{Done, ReportKind, ReportRequest};
use crate::reports::{Channel, Desk, Kind, MESSAGE, Report, Scrub, email_reads};
use anyhow::Result;

pub(super) fn offered() -> bool {
    Channel::here().is_some()
}

pub(super) fn take(q: ReportRequest, scrub: Option<Scrub>) -> Result<Done> {
    let (Some(to), Some(desk)) = (Channel::here(), Desk::here()) else {
        return Err(no(404, "this computer has nowhere to send it"));
    };
    let (kind, report) = made(q, &scrub.unwrap_or_else(Scrub::shut))?;
    desk.post(kind, &report)?;
    crate::work::spawn("report", move || desk.send(&to, chrono::Utc::now()));
    Ok(Done { said: "Thank you".into() })
}

fn made(q: ReportRequest, scrub: &Scrub) -> Result<(Kind, Report)> {
    if q.message.trim().is_empty() {
        return Err(no(400, "there is nothing to send"));
    }
    let email = q.email.unwrap_or_default();
    if !email.trim().is_empty() && !email_reads(&email) {
        return Err(no(400, format!("{} is not an email address", email.trim())));
    }
    let (kind, report) = match q.kind {
        ReportKind::Feedback if q.message.chars().count() > MESSAGE => {
            return Err(no(400, format!("that is longer than {MESSAGE} characters")));
        }
        ReportKind::Feedback => {
            (Kind::Feedback, Report::feedback(&q.version, &q.message, &email, None, scrub))
        }
        ReportKind::Crash => {
            let trace = q.backtrace.unwrap_or_default();
            (Kind::Crash, Report::crash(&q.version, &q.message, "app", &trace, scrub))
        }
    };
    Ok((kind, report.of_phone(&q.os)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(kind: ReportKind, message: &str) -> ReportRequest {
        ReportRequest {
            key: "k".into(),
            kind,
            message: message.into(),
            email: None,
            backtrace: Some(
                "at open (/Users/ann/secret-repo/app.tsx:3:4)\nat Row (main.jsbundle:1:88123)".into(),
            ),
            version: "0.1.0".into(),
            os: "27.0".into(),
        }
    }

    #[test]
    fn a_phone_speaks_for_itself_and_tells_no_names() {
        let scrub = Scrub::new(["secret-repo"]);
        let (kind, said) = made(asked(ReportKind::Feedback, " The list jumps "), &scrub).unwrap();
        assert_eq!((kind, said.message.as_str()), (Kind::Feedback, "The list jumps"));
        assert_eq!(
            (said.platform.as_str(), said.os.as_str(), said.version.as_str()),
            ("ios", "27.0", "0.1.0")
        );
        assert!(said.log.is_none() && said.backtrace.is_none());

        let (kind, fell) = made(asked(ReportKind::Crash, "no secret-repo here"), &scrub).unwrap();
        assert_eq!(kind, Kind::Crash);
        assert!(fell.body().contains("at Row (main.jsbundle:1:88123)"), "{}", fell.body());
        assert!(!fell.body().contains("secret-repo") && !fell.body().contains("ann"), "{}", fell.body());
    }

    #[test]
    fn what_the_site_would_refuse_is_refused_here() {
        let scrub = Scrub::new(["x"]);
        assert!(made(asked(ReportKind::Feedback, "  "), &scrub).is_err());
        assert!(made(asked(ReportKind::Feedback, &"a".repeat(MESSAGE + 1)), &scrub).is_err());
        let wrong = ReportRequest { email: Some("ann".into()), ..asked(ReportKind::Feedback, "Hi") };
        assert!(made(wrong, &scrub).is_err());
    }
}
