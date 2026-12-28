use std::io::Write as _;
use std::process::ChildStdin;

pub fn write_while_the_answer_is_read(mut stdin: ChildStdin, bytes: Vec<u8>) {
    crate::work::spawn("pipe", move || {
        let _ = stdin.write_all(&bytes);
    });
}
