use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Said<T> {
    This(T),
    Late,
    Broke,
}

pub(super) fn each<T, F>(ask: Vec<F>, soon: Duration) -> Vec<Said<T>>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tell, hear) = channel();
    let until = Instant::now() + soon;
    let mut out: Vec<Said<T>> = ask.iter().map(|_| Said::Late).collect();
    for (at, f) in ask.into_iter().enumerate() {
        let tell = tell.clone();
        crate::work::spawn("phone read", move || {
            let said = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            let _ = tell.send((at, said.map_or(Said::Broke, Said::This)));
        });
    }
    drop(tell);
    loop {
        match hear.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok((at, said)) => out[at] = said,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return out,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_one_is_late_and_holds_nobody_up() {
        type Ask = Box<dyn FnOnce() -> u8 + Send>;
        let ask: Vec<Ask> = vec![
            Box::new(|| 1),
            Box::new(|| {
                std::thread::sleep(Duration::from_secs(20));
                2
            }),
            Box::new(|| std::panic::resume_unwind(Box::new(()))),
            Box::new(|| 4),
        ];
        let began = Instant::now();
        let out = each(ask, Duration::from_secs(1));
        assert_eq!(out, [Said::This(1), Said::Late, Said::Broke, Said::This(4)]);
        assert!(began.elapsed() < Duration::from_secs(10));
        let began = Instant::now();
        assert_eq!(each(vec![|| 1], Duration::from_secs(60)), [Said::This(1)]);
        assert!(began.elapsed() < Duration::from_secs(30));
        assert_eq!(each(Vec::<fn() -> u8>::new(), Duration::from_secs(60)), []);
    }
}
