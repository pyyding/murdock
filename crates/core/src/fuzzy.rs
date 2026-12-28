use std::ops::Range;

const APART_MOST: u32 = 3;

const MOST_THREADS: usize = 8;
const EACH_THREAD: usize = 4_000;

const NEAR_LETTERS: usize = 4;

mod cost {
    pub const LATER: u32 = 1;
    pub const FOLDER: u32 = 2;
    pub const INSIDE: u32 = 4;
    pub const CUT: u32 = 1;
    pub const NEXT: u32 = 3;
    pub const PAST: u32 = 5;
    pub const SKIP: u32 = 1;
    pub const SLIP: u32 = 1;
    pub const ASIDE: u32 = 2;
}

#[derive(Debug, Clone, Copy)]
pub enum Field<'a> {
    Path(&'a str),
    Text(&'a str),
    Aside(&'a str),
}

impl<'a> Field<'a> {
    pub fn text(self) -> &'a str {
        match self {
            Field::Path(t) | Field::Text(t) | Field::Aside(t) => t,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fit {
    whole: Whole,
    loose: u32,
    cost: u32,
    after: u32,
    length: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Whole {
    #[default]
    Written,
    Letters,
    Stem,
    No,
}

impl Fit {
    pub fn after(mut self, n: usize) -> Self {
        self.after = n.min(u32::MAX as usize) as u32;
        self
    }

    pub fn whole(&self) -> bool {
        self.whole != Whole::No
    }

    pub fn sure(&self) -> bool {
        self.loose == 0
    }
}

#[derive(Debug, Default)]
pub struct Query {
    typed: String,
    words: Vec<Letters>,
    letters: Vec<char>,
}

impl Query {
    pub fn new(typed: &str) -> Self {
        let read = typed.split_whitespace().map(|w| Letters::of(Field::Text(w)));
        let words: Vec<Letters> = read.filter(|w| !w.chars.is_empty()).collect();
        let letters = words.iter().flat_map(|w| w.chars.iter().copied()).collect();
        Query { typed: typed.trim().to_lowercase(), letters, words }
    }

    pub fn is_empty(&self) -> bool {
        self.typed.is_empty()
    }

    pub fn held_by(&self, texts: &[&str]) -> bool {
        if self.words.is_empty() {
            return texts.iter().any(|t| t.to_lowercase().contains(&self.typed));
        }
        let read: Vec<Letters> = texts.iter().map(|t| Letters::of(Field::Text(t))).collect();
        self.words.iter().all(|w| read.iter().any(|l| l.runs(w).next().is_some()))
    }

    pub fn lit_runs(&self, text: &str) -> Vec<Range<usize>> {
        let read = Letters::of(Field::Text(text));
        let runs = self.words.iter().filter_map(|w| Some((read.runs(w).next()?, w.chars.len())));
        read.ranges(runs.flat_map(|(k, n)| k..k + n).collect())
    }

    pub fn is(&self, text: &str) -> bool {
        !self.letters.is_empty() && Letters::of(Field::Text(text)).chars == self.letters
    }

    pub fn lit(&self, fields: &[Field]) -> Vec<Vec<Range<usize>>> {
        let mut read: Vec<(Letters, Table)> =
            fields.iter().map(|f| (Letters::of(*f), Table::default())).collect();
        let mut on: Vec<Vec<usize>> = vec![Vec::new(); fields.len()];
        for word in &self.words {
            let best = read
                .iter_mut()
                .enumerate()
                .filter_map(|(ix, (letters, table))| Some((letters.place(word, Looks::Nearly, table)?, ix)))
                .min_by_key(|(p, _)| p.worth());
            if let Some((place, ix)) = best {
                let (letters, table) = &read[ix];
                on[ix].extend(letters.letters_at(&word.chars, &place, table));
            }
        }
        on.into_iter().zip(&read).map(|(at, (l, _))| l.ranges(at)).collect()
    }
}

pub fn rank<T: Sync>(
    query: &Query,
    items: &[T],
    max: usize,
    fit: impl Fn(&mut Reader, &T) -> Option<Fit> + Sync,
) -> Vec<(usize, Fit)> {
    if query.is_empty() {
        return (0..items.len().min(max)).map(|ix| (ix, Fit::default())).collect();
    }
    if query.words.is_empty() {
        return Vec::new();
    }
    let mut found = scan(query, Looks::Runs, items, &fit);
    if found.len() < max {
        let looks = if found.is_empty() { Looks::Nearly } else { Looks::Apart };
        found = scan(query, looks, items, &fit);
    }
    if found.len() > max {
        found.select_nth_unstable(max);
        found.truncate(max);
    }
    found.sort_unstable();
    found.into_iter().map(|(fit, ix)| (ix, fit)).collect()
}

pub fn keep_sure(lists: &mut [&mut Vec<(usize, Fit)>]) {
    if lists.iter().any(|l| l.iter().any(|(_, f)| f.sure())) {
        lists.iter_mut().for_each(|l| l.retain(|(_, f)| f.sure()));
    }
}

fn scan<T: Sync>(
    query: &Query,
    looks: Looks,
    items: &[T],
    fit: &(impl Fn(&mut Reader, &T) -> Option<Fit> + Sync),
) -> Vec<(Fit, usize)> {
    let part = |from: usize, items: &[T]| -> Vec<(Fit, usize)> {
        let mut reader = Reader { query, looks, read: Vec::new(), table: Table::default() };
        let fits = items.iter().enumerate();
        fits.filter_map(|(ix, item)| Some((fit(&mut reader, item)?, from + ix))).collect()
    };
    // std's available_parallelism reads /proc/self/cgroup on Linux: a list drawn from never asks.
    if items.len() <= EACH_THREAD {
        return part(0, items);
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(MOST_THREADS));
    let each = items.len().div_ceil(threads).max(EACH_THREAD);
    std::thread::scope(|s| {
        let part = &part;
        let parts: Vec<_> = items
            .chunks(each)
            .enumerate()
            .map(|(n, c)| crate::work::spawn_scoped(s, "fuzzy", move || part(n * each, c)))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Looks {
    Runs,
    Apart,
    Nearly,
}

pub struct Reader<'q> {
    query: &'q Query,
    looks: Looks,
    read: Vec<Letters>,
    table: Table,
}

impl Reader<'_> {
    pub fn fit(&mut self, fields: &[Field]) -> Option<Fit> {
        let Reader { query, looks, read, table } = self;
        if *looks != Looks::Nearly
            && !query.words.iter().all(|w| fields.iter().any(|f| could_hold(f.text(), &w.chars)))
        {
            return None;
        }
        read.resize_with(read.len().max(fields.len()), Letters::default);
        for (l, f) in read.iter_mut().zip(fields) {
            l.read(*f);
        }
        let read = &read[..fields.len()];
        let mut fit = Fit { whole: Whole::No, ..Fit::default() };
        for word in &query.words {
            let (loose, cost) =
                read.iter().filter_map(|l| l.place(word, *looks, table)).map(|p| p.worth()).min()?;
            fit.loose += loose;
            fit.cost += cost;
        }
        for (l, f) in read.iter().zip(fields) {
            fit.whole = fit.whole.min(l.whole(*f, query));
            if let Field::Path(p) = f {
                fit.length = p.len() as u32;
            }
        }
        Some(fit)
    }
}

fn could_hold(text: &str, word: &[char]) -> bool {
    let mut left = word.iter().copied();
    let mut want = left.next();
    for b in text.bytes() {
        if !b.is_ascii() {
            return true;
        }
        if want == Some(char::from(b.to_ascii_lowercase())) {
            want = left.next();
        }
    }
    want.is_none()
}

#[derive(Debug, Default)]
struct Letters {
    chars: Vec<char>,
    bytes: Vec<Range<u32>>,
    starts: Vec<bool>,
    name: usize,
    path: bool,
    aside: bool,
}

#[derive(Debug, Clone, Copy)]
struct Place {
    how: How,
    cost: u32,
}

#[derive(Debug, Clone, Copy)]
enum How {
    Run { first: usize },
    Nearly { first: usize, right: usize, slip: Slip },
    Apart { last: usize },
}

impl How {
    fn loose(self) -> u32 {
        match self {
            How::Run { .. } => 0,
            How::Nearly { .. } => 1,
            How::Apart { .. } => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slip {
    Missing,
    Swapped,
    Wrong,
    Extra,
}

impl Slip {
    fn cost(self) -> u32 {
        if self == Slip::Missing { 0 } else { cost::SLIP }
    }

    fn in_text(self) -> usize {
        usize::from(matches!(self, Slip::Missing | Slip::Wrong))
    }

    fn in_typed(self) -> usize {
        usize::from(matches!(self, Slip::Wrong | Slip::Extra))
    }
}

impl Place {
    fn worth(&self) -> (u32, u32) {
        (self.how.loose(), self.cost)
    }
}

#[derive(Debug, Default)]
struct Table {
    cost: Vec<u32>,
    from: Vec<u32>,
}

const NONE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Step {
    cost: u32,
    from: usize,
}

impl Step {
    const NONE: Step = Step { cost: NONE, from: 0 };

    fn plus(self, more: u32) -> Step {
        Step { cost: self.cost.saturating_add(more), ..self }
    }
}

#[derive(Debug, Clone, Copy)]
struct Cheapest {
    word: Step,
    last: Step,
    past: Step,
    skip: Step,
}

impl Cheapest {
    const NONE: Cheapest =
        Cheapest { word: Step::NONE, last: Step::NONE, past: Step::NONE, skip: Step::NONE };

    fn passed(&mut self, step: Step, n: usize) {
        self.word = self.word.min(step);
        let all_left_out = Step { cost: step.cost + (n - 1 - step.from) as u32, ..step };
        self.skip = self.skip.min(all_left_out);
    }

    fn new_word(&mut self) {
        self.past = self.past.min(self.last);
        self.last = self.word;
        (self.word, self.skip) = (Step::NONE, Step::NONE);
    }

    fn skipped_to(&self, k: usize, n: usize) -> Step {
        Step { cost: self.skip.cost + k as u32 - n as u32 + cost::SKIP, ..self.skip }
    }
}

impl Letters {
    fn of(field: Field) -> Self {
        let mut l = Letters::default();
        l.read(field);
        l
    }

    fn read(&mut self, field: Field) {
        self.chars.clear();
        self.bytes.clear();
        self.starts.clear();
        self.name = 0;
        self.path = matches!(field, Field::Path(_));
        self.aside = matches!(field, Field::Aside(_));
        let mut before = Kind::Between;
        for (at, c) in field.text().char_indices() {
            let kind = Kind::of(c);
            let start = match (before, kind) {
                (_, Kind::Accent) => continue,
                (_, Kind::Between) => {
                    if c == '/' && self.path {
                        self.name = self.chars.len();
                    }
                    before = kind;
                    continue;
                }
                (Kind::Capital, Kind::Small) => {
                    if let Some(capital) = self.starts.last_mut() {
                        *capital = true;
                    }
                    false
                }
                (Kind::Small, Kind::Capital) => true,
                _ => before != kind,
            };
            before = kind;
            self.chars.push(folded(c));
            self.bytes.push(at as u32..(at + c.len_utf8()) as u32);
            self.starts.push(start);
        }
        if self.name == self.chars.len() {
            self.name = 0;
        }
    }

    fn begin(&self, k: usize) -> u32 {
        let inside = if self.starts[k] { 0 } else { cost::INSIDE };
        let place = match (self.path, k) {
            (false, _) => 0,
            (true, k) if k < self.name => cost::FOLDER,
            (true, k) if k > self.name => cost::LATER,
            _ => 0,
        };
        inside + place + if self.aside { cost::ASIDE } else { 0 }
    }

    fn end(&self, k: usize) -> u32 {
        if self.path && self.starts.get(k + 1) == Some(&false) { cost::CUT } else { 0 }
    }

    fn runs<'a>(&'a self, word: &'a Letters) -> impl Iterator<Item = usize> + 'a {
        let typed = &word.chars[..];
        let meant = |k: usize| {
            let mut edges = self.starts[k..].iter().zip(&word.starts).skip(1);
            self.starts[k] || edges.all(|(here, typed)| !here || *typed)
        };
        (0..(self.chars.len() + 1).saturating_sub(typed.len()))
            .filter(move |&k| self.chars[k] == typed[0] && self.chars[k..].starts_with(typed) && meant(k))
    }

    fn place(&self, word: &Letters, looks: Looks, table: &mut Table) -> Option<Place> {
        self.runs(word)
            .map(|k| Place {
                how: How::Run { first: k },
                cost: self.begin(k) + self.end(k + word.chars.len() - 1),
            })
            .min_by_key(|p| p.cost)
            .or_else(|| (looks == Looks::Nearly).then(|| self.nearly(&word.chars)).flatten())
            .or_else(|| (looks != Looks::Runs).then(|| self.apart(&word.chars, table)).flatten())
    }

    fn apart(&self, word: &[char], table: &mut Table) -> Option<Place> {
        let n = self.chars.len();
        let Table { cost, from } = table;
        for t in [&mut *cost, &mut *from] {
            t.clear();
            t.resize(word.len() * n, NONE);
        }
        let most = 2 * word.len() as u32 + APART_MOST;
        for k in (0..n).filter(|&k| self.starts[k] && self.chars[k] == word[0]) {
            cost[k] = self.begin(k);
        }
        for (i, &typed) in word.iter().enumerate().skip(1) {
            let (done, row) = cost.split_at_mut(i * n);
            let above = &done[(i - 1) * n..];
            let mut cheapest = Cheapest::NONE;
            for k in 1..n {
                let before = Step { cost: above[k - 1], from: k - 1 };
                if before.cost != NONE && (self.starts[k] || !self.digit(k - 1)) {
                    cheapest.passed(before, n);
                }
                if self.starts[k] {
                    cheapest.new_word();
                }
                if self.chars[k] != typed {
                    continue;
                }
                let best = match self.starts[k] {
                    true => before.min(cheapest.last.plus(cost::NEXT)).min(cheapest.past.plus(cost::PAST)),
                    false if cheapest.skip == Step::NONE => before,
                    false => before.min(cheapest.skipped_to(k, n)),
                };
                if best.cost <= most {
                    (row[k], from[i * n + k]) = (best.cost, best.from as u32);
                }
            }
        }
        let end = &cost[(word.len() - 1) * n..];
        (0..n)
            .filter(|&k| end[k] != NONE)
            .map(|k| Place { how: How::Apart { last: k }, cost: end[k] + self.end(k) })
            .min_by_key(|p| p.cost)
    }

    fn digit(&self, k: usize) -> bool {
        self.chars[k].is_numeric()
    }

    fn nearly(&self, word: &[char]) -> Option<Place> {
        if word.len() < NEAR_LETTERS {
            return None;
        }
        let one_off = |k: usize| {
            let text = &self.chars[k..];
            let right = word.iter().zip(text).take_while(|(a, b)| a == b).count();
            let wrong = word.get(right).filter(|c| right > 0 && !c.is_numeric())?;
            let typed = &word[right + 1..];
            let shown = |skip: usize| {
                let ends = self.starts.get(k + right + skip + typed.len()) != Some(&false);
                text[right..].get(skip..).is_some_and(|t| t.starts_with(typed)) && (typed.len() > 1 || ends)
            };
            let instead = text.get(right).filter(|c| !c.is_numeric());
            if instead.is_some() && text[right + 1..].starts_with(&word[right..]) {
                return Some((right, Slip::Missing));
            }
            if instead.is_some() && typed.first() == instead && text.get(right + 1) == Some(wrong) {
                return text[right + 2..].starts_with(&typed[1..]).then_some((right, Slip::Swapped));
            }
            if instead.is_some() && !typed.is_empty() && shown(1) {
                return Some((right, Slip::Wrong));
            }
            shown(0).then_some((right, Slip::Extra))
        };
        (0..self.chars.len())
            .filter(|&k| self.starts[k] && self.chars[k] == word[0])
            .filter_map(|k| Some((k, one_off(k)?)))
            .map(|(k, (right, slip))| Place {
                how: How::Nearly { first: k, right, slip },
                cost: self.begin(k) + slip.cost(),
            })
            .min_by_key(|p| p.cost)
    }

    fn letters_at(&self, word: &[char], place: &Place, table: &Table) -> Vec<usize> {
        match place.how {
            How::Run { first } => (first..first + word.len()).collect(),
            How::Nearly { first, right, slip } => {
                let after = first + right + slip.in_text();
                (first..first + right).chain(after..after + word.len() - right - slip.in_typed()).collect()
            }
            How::Apart { last } => {
                let mut at = vec![last];
                for i in (1..word.len()).rev() {
                    at.push(table.from[i * self.chars.len() + at[at.len() - 1]] as usize);
                }
                at
            }
        }
    }

    fn ranges(&self, mut letters: Vec<usize>) -> Vec<Range<usize>> {
        letters.sort_unstable();
        letters.dedup();
        let mut out: Vec<Range<usize>> = Vec::new();
        for k in letters {
            let (from, to) = (self.bytes[k].start as usize, self.bytes[k].end as usize);
            match out.last_mut() {
                Some(r) if r.end == from => r.end = to,
                _ => out.push(from..to),
            }
        }
        out
    }

    fn whole(&self, field: Field, query: &Query) -> Whole {
        let name = &self.chars[self.name..];
        let typed = &query.letters[..];
        let text = field.text();
        if name == typed || self.chars == typed {
            let written = [text, text.rsplit('/').next().unwrap_or(text)]
                .iter()
                .any(|t| t.to_lowercase() == query.typed);
            return if written { Whole::Written } else { Whole::Letters };
        }
        let stem = self.path
            && name.starts_with(typed)
            && text.as_bytes().get(self.bytes[self.name + typed.len() - 1].end as usize) == Some(&b'.');
        if stem { Whole::Stem } else { Whole::No }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Between,
    Small,
    Capital,
    Digit,
    Accent,
}

impl Kind {
    fn of(c: char) -> Self {
        match c {
            'a'..='z' => Kind::Small,
            'A'..='Z' => Kind::Capital,
            '0'..='9' => Kind::Digit,
            c if c.is_ascii() => Kind::Between,
            '\u{300}'..='\u{36f}' => Kind::Accent,
            c if c.is_numeric() => Kind::Digit,
            c if c.is_uppercase() => Kind::Capital,
            c if c.is_alphabetic() => Kind::Small,
            _ => Kind::Between,
        }
    }
}

fn folded(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    match c.to_lowercase().next().unwrap_or(c) {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ŧ' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths<'a>(typed: &str, list: &[&'a str]) -> Vec<&'a str> {
        let found = rank(&Query::new(typed), list, list.len(), |r, p| r.fit(&[Field::Path(p)]));
        found.into_iter().map(|(ix, _)| list[ix]).collect()
    }

    fn rows<'a>(typed: &str, list: &[&[Field<'a>]]) -> Vec<&'a str> {
        let found = rank(&Query::new(typed), list, list.len(), |r, fields| r.fit(fields));
        found.into_iter().map(|(ix, _)| list[ix][0].text()).collect()
    }

    fn marked(text: &str, lit: &[Range<usize>]) -> String {
        let mut out = String::new();
        let mut at = 0;
        for r in lit {
            out += &format!("{}[{}]", &text[at..r.start], &text[r.clone()]);
            at = r.end;
        }
        out + &text[at..]
    }

    fn texts<'a>(typed: &str, list: &[&'a str]) -> Vec<&'a str> {
        let list: Vec<[Field; 1]> = list.iter().map(|t| [Field::Text(t)]).collect();
        let list: Vec<&[Field]> = list.iter().map(|r| r.as_slice()).collect();
        rows(typed, &list)
    }

    #[test]
    fn the_file_name_begun_comes_first_then_a_later_word_of_it_then_a_folder() {
        assert_eq!(
            paths("cart", &["cart/item.rs", "src/use-cart.rs", "src/cart-item.rs"]),
            ["src/cart-item.rs", "src/use-cart.rs", "cart/item.rs"]
        );
    }

    #[test]
    fn inside_a_word_comes_after_every_word_begun() {
        assert_eq!(paths("cart", &["scart.rs", "carts/item.rs"]), ["carts/item.rs", "scart.rs"]);
        assert_eq!(texts("server", &["observer", "HTTPServer"]), ["HTTPServer", "observer"]);
    }

    #[test]
    fn a_path_word_cut_short_costs_less_than_a_folder() {
        assert_eq!(
            paths("cart", &["cart/a.rs", "src/carts.rs", "src/cart-x.rs"]),
            ["src/cart-x.rs", "src/carts.rs", "cart/a.rs"]
        );
    }

    #[test]
    fn a_word_beside_the_name_counts_less_than_one_in_it_and_more_than_one_inside_a_word() {
        let inside: &[Field] = &[Field::Text("scart")];
        let aside: &[Field] = &[Field::Text("other"), Field::Aside("cart items")];
        let named: &[Field] = &[Field::Text("cart fix")];
        assert_eq!(rows("cart", &[inside, aside, named]), ["cart fix", "other", "scart"]);
    }

    #[test]
    fn letters_apart_go_on_at_the_next_word_before_past_one_and_skip_inside_a_word_before_either() {
        assert_eq!(
            texts("uc", &["user-big-controller", "user-controller"]),
            ["user-controller", "user-big-controller"]
        );
        assert_eq!(texts("uc", &["ux-c", "uxc"]), ["uxc", "ux-c"]);
        assert_eq!(texts("abc", &["axbxc", "abxxc"]), ["abxxc", "axbxc"], "one gap before two");
    }

    #[test]
    fn letters_too_far_apart_are_there_by_chance() {
        assert_eq!(texts("ab", &["axxxxxxxb", "axxxxxxb"]), ["axxxxxxb"]);
    }

    #[test]
    fn one_letter_may_be_wrong_in_a_word_of_four_or_more() {
        assert_eq!(texts("cxrt", &["cart"]), ["cart"]);
        assert!(texts("cxt", &["cat"]).is_empty());
    }

    #[test]
    fn a_letter_left_out_costs_nothing_and_any_other_slip_one() {
        assert_eq!(paths("pakage", &["pakbge.rs", "package.rs"]), ["package.rs", "pakbge.rs"]);
        for slipped in ["pacakge", "packagee", "pakage", "pacage"] {
            assert_eq!(paths(slipped, &["package.json"]), ["package.json"], "{slipped}");
        }
    }

    #[test]
    fn a_name_typed_whole_comes_first_as_written_then_by_its_letters_then_without_its_ending() {
        let list = ["x/cart.rsx", "x/cart.rs.orig", "x/cart-rs", "x/cart.rs"];
        assert_eq!(paths("cart.rs", &list), ["x/cart.rs", "x/cart-rs", "x/cart.rs.orig", "x/cart.rsx"]);
        let found = rank(&Query::new("cart.rs"), &list, 4, |r, p| r.fit(&[Field::Path(p)]));
        let whole: Vec<bool> = found.iter().map(|(_, f)| f.whole()).collect();
        assert_eq!(whole, [true, true, true, false]);
    }

    #[test]
    fn what_fits_equally_well_goes_to_the_callers_order_then_the_shorter_path_then_the_order_given() {
        assert_eq!(paths("cart", &["src/long/cart.rs", "src/cart.rs"]), ["src/cart.rs", "src/long/cart.rs"]);
        assert_eq!(paths("cart", &["b/cart.rs", "a/cart.rs"]), ["b/cart.rs", "a/cart.rs"]);
        let list = ["src/cart.rs", "src/long/cart.rs"];
        let recent = |p: &&str| usize::from(*p == "src/cart.rs");
        let found =
            rank(&Query::new("cart"), &list, 2, |r, p| r.fit(&[Field::Path(p)]).map(|f| f.after(recent(p))));
        assert_eq!(
            found.iter().map(|(ix, _)| list[*ix]).collect::<Vec<_>>(),
            ["src/long/cart.rs", "src/cart.rs"]
        );
    }

    #[test]
    fn case_accents_and_separators_are_not_read() {
        for written in ["Café", "Cafe\u{301}", "CA-FE", "ca_fé"] {
            assert!(Query::new("cafe").is(written), "{written}");
        }
        assert_eq!(texts("cafe", &["Crème Café"]), ["Crème Café"]);
    }

    #[test]
    fn digits_are_never_left_out_and_a_word_not_begun_is_not_gone_on_from() {
        assert!(texts("12", &["102"]).is_empty());
        assert!(texts("ana", &["Joan Adams"]).is_empty());
        assert_eq!(paths("hook-url", &["webhook-url.ts"]), ["webhook-url.ts"]);
    }

    #[test]
    fn nothing_typed_fits_everything_in_its_order_and_signs_alone_fit_no_name() {
        let list = ["c", "b", "a"];
        assert_eq!(paths("  ", &list), list);
        assert!(Query::new("  ").is_empty());
        let signs = Query::new("->");
        assert!(!signs.is_empty());
        assert!(paths("->", &["a->b"]).is_empty());
        assert!(signs.held_by(&["a -> b"]) && !signs.held_by(&["a - b"]));
    }

    #[test]
    fn a_list_in_its_own_order_holds_only_runs() {
        assert!(Query::new("compose docker").held_by(&["docker-compose.yml"]));
        assert!(Query::new("acme dockercom").held_by(&["acme/web", "docker-compose.yml"]));
        assert!(!Query::new("pkgjson").held_by(&["package.json"]));
        let text = "docker-compose.yml";
        assert_eq!(marked(text, &Query::new("compose").lit_runs(text)), "docker-[compose].yml");
    }

    #[test]
    fn the_letters_lit_are_the_letters_found() {
        let lit = |typed: &str, text: &str| marked(text, &Query::new(typed).lit(&[Field::Path(text)])[0]);
        assert_eq!(lit("dockercom", "docker-compose.yml"), "[docker]-[com]pose.yml");
        assert_eq!(lit("pkgjson", "package.json"), "[p]ac[k]a[g]e.[json]");
        assert_eq!(lit("usrctl", "src/users/user.controller.ts"), "src/users/[us]e[r].[c]on[t]ro[l]ler.ts");
        assert_eq!(lit("pacakge", "package.json"), "[package].json", "swapped");
        assert_eq!(lit("packagee", "package.json"), "[package].json", "one too many");
        assert_eq!(lit("pakage", "package.json"), "[pa]c[kage].json", "one missing");
        assert_eq!(lit("pakage", "pakbge.rs"), "[pak]b[ge].rs", "one wrong");
        let (name, aside) = ("Ann Lee", "ann-lee");
        let lit = Query::new("lee ann").lit(&[Field::Text(name), Field::Aside(aside)]);
        assert_eq!([marked(name, &lit[0]), marked(aside, &lit[1])], ["[Ann] [Lee]", "ann-lee"]);
        assert!(Query::new("cart").is("Cart"));
    }

    #[test]
    fn a_sure_list_leaves_out_what_another_list_has_only_loosely() {
        let fits =
            |typed: &str, list: &[&str]| rank(&Query::new(typed), list, 9, |r, p| r.fit(&[Field::Path(p)]));
        let (mut apart, mut run) = (fits("pkgjson", &["package.json"]), fits("pkgjson", &["pkgjson.rs"]));
        assert!(!apart[0].1.sure() && run[0].1.sure());
        keep_sure(&mut [&mut apart, &mut run]);
        assert_eq!((apart.len(), run.len()), (0, 1));
        let mut loose = fits("pkgjson", &["package.json"]);
        keep_sure(&mut [&mut loose]);
        assert_eq!(loose.len(), 1);
    }
}
