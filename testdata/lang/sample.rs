//! A store of books.
use std::collections::HashMap;

pub const MAX: usize = 3;
static NAME: &str = "books";

/// One book.
#[derive(Debug, Clone)]
pub struct Book {
    pub id: u32,
    label: String,
}

pub enum State { Open, Closed(u8) }

pub trait Store {
    fn load(&self) -> Vec<Book>;
}

impl Store for Vec<Book> {
    fn load(&self) -> Vec<Book> {
        self.iter().cloned().collect()
    }
}

impl Book {
    pub fn new(id: u32) -> Self {
        let label = format!("book {id}");
        Book { id, label }
    }
}

macro_rules! twice { ($e:expr) => { $e; $e }; }

mod inner {
    pub type Map = super::HashMap<u32, super::Book>;
}

fn main() {
    /* block
       comment */
    let a = Book::new(1);
    if a.id == MAX as u32 { println!("{}", NAME); }
    twice!(a.clone());
}
