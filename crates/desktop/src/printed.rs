//! What a command prints. Whoever reads it may leave before the end, as `| head` does: one that only reads ends there
//! without a word, as other programs do, and one that writes goes on to its end, so nothing is left half done.
//! The macros here stand in for the ones of `std`, which panic.

use std::fmt::Arguments;
use std::io::{ErrorKind, Write};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// `println!`, which goes on without its reader where the command writes.
macro_rules! println {
    () => { crate::printed::out(format_args!("\n")) };
    ($($said:tt)*) => { crate::printed::out(format_args!("{}\n", format_args!($($said)*))) };
}
macro_rules! print {
    ($($said:tt)*) => { crate::printed::out(format_args!($($said)*)) };
}
macro_rules! eprintln {
    () => { crate::printed::err(format_args!("\n")) };
    ($($said:tt)*) => { crate::printed::err(format_args!("{}\n", format_args!($($said)*))) };
}
macro_rules! eprint {
    ($($said:tt)*) => { crate::printed::err(format_args!($($said)*)) };
}

const EXIT_SIGPIPE: i32 = 128 + 13;

/// Whether the command that runs writes anything.
static WRITES: AtomicBool = AtomicBool::new(false);
static OUT_LEFT: AtomicBool = AtomicBool::new(false);
static ERR_LEFT: AtomicBool = AtomicBool::new(false);

pub fn by_what_writes(writes: bool) {
    WRITES.store(writes, SeqCst);
}

/// Whether nobody reads all of what is said, so nobody can say yes to it.
pub fn reader_left() -> bool {
    OUT_LEFT.load(SeqCst) || ERR_LEFT.load(SeqCst)
}

pub fn out(said: Arguments) {
    // no folder: a test keeps what it prints.
    match cfg!(test) {
        true => std::print!("{said}"),
        false => say(&mut std::io::stdout(), &OUT_LEFT, said),
    }
}

pub fn err(said: Arguments) {
    // no folder: a test keeps what it prints.
    match cfg!(test) {
        true => std::eprint!("{said}"),
        false => say(&mut std::io::stderr(), &ERR_LEFT, said),
    }
}

fn say(to: &mut impl Write, left: &AtomicBool, said: Arguments) {
    if left.load(SeqCst) {
        return;
    }
    match to.write_fmt(said) {
        Err(e) if e.kind() == ErrorKind::BrokenPipe => {
            left.store(true, SeqCst);
            ends_what_reads();
        }
        Err(e) => panic!("failed printing: {e}"),
        Ok(()) => {}
    }
}

/// Ends a command that only reads.
pub fn ends_what_reads() {
    if !WRITES.load(SeqCst) {
        std::process::exit(EXIT_SIGPIPE);
    }
}
