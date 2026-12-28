//! Which file of the project an import path leads to: the ones a project makes up itself (`#/x`, `@/x`), and the
//! relative ones. How an ecosystem declares its own is in its spec (`deps/<name>.toml`, `[[shortcut]]`).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

use super::deps::plain;
use super::deps::spec::{self, ShortcutRule, Spec};
use super::lang::Lang;
use crate::text::join;

/// Where an import path leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lead {
    /// To a file of the project. `module` is its path as an import writes one: no ending, and no `/index`.
    File { path: String, module: String },
    /// To a place in the project where no such file is.
    Gone(String),
    /// To this library, which the project gives a name of its own.
    Library(String),
    /// It cannot be a library's name, and no file read here says what it stands for.
    Unknown,
    /// Nowhere in the project: a library's name.
    Elsewhere,
}

/// What one of the project's files says its import paths stand for. Folders are from the checkout's root.
#[derive(Debug, Default)]
struct Declared {
    paths: Vec<(String, Vec<Target>)>,
    /// The folder any path is tried in.
    base: Option<String>,
}

#[derive(Debug, Clone)]
enum Target {
    In(String),
    Library(String),
}

#[derive(Debug, Default)]
struct Folder {
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
}

/// A spec, which of its rules, and the folder asked from.
type Place = (String, usize, String);

/// The shortcuts of one checkout, each file and folder read once: made anew for each question.
#[derive(Debug, Default)]
pub struct Shortcuts {
    /// None where there is no checkout: every path then leads elsewhere.
    root: Option<PathBuf>,
    specs: OnceLock<Vec<Spec>>,
    folders: Mutex<HashMap<String, Arc<Folder>>>,
    declared: Mutex<HashMap<Place, Arc<Vec<Declared>>>>,
    leads: Mutex<HashMap<String, HashMap<String, Lead>>>,
}

fn held<K: std::hash::Hash + Eq, V: Clone>(
    memo: &Mutex<HashMap<K, V>>,
    key: K,
    make: impl FnOnce() -> V,
) -> V {
    let lock = || memo.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = lock().get(&key) {
        return v.clone();
    }
    let v = make();
    lock().insert(key, v.clone());
    v
}

pub(super) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn is_relative(path: &str) -> bool {
    matches!(path, "." | "..") || path.starts_with("./") || path.starts_with("../")
}

/// JSON as config files are written: with comments, and a comma after the last of a list.
fn relaxed(text: &str) -> Option<Value> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut in_string = false;
    while let Some(c) = rest.next() {
        match c {
            '\\' if in_string => {
                out.push(c);
                out.extend(rest.next());
            }
            '"' => {
                in_string = !in_string;
                out.push(c);
            }
            '/' if !in_string && rest.peek() == Some(&'/') => while rest.next_if(|c| *c != '\n').is_some() {},
            '/' if !in_string && rest.peek() == Some(&'*') => {
                rest.next();
                let mut last = ' ';
                for c in rest.by_ref() {
                    if (last, c) == ('*', '/') {
                        break;
                    }
                    last = c;
                }
            }
            ']' | '}' if !in_string => {
                let kept = out.trim_end().trim_end_matches(',').len();
                out.truncate(kept);
                out.push(c);
            }
            c => out.push(c),
        }
    }
    serde_json::from_str(&out).ok()
}

fn at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, key| v.get(key))
}

/// Every string at `path`, through the lists on the way: `references.path`.
fn strings(value: &Value, path: &str) -> Vec<String> {
    let mut now = vec![value];
    for key in path.split('.') {
        now = now.into_iter().filter_map(|v| v.get(key)).flat_map(each).collect();
    }
    now.into_iter().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

fn each(value: &Value) -> Vec<&Value> {
    value.as_array().map_or_else(|| vec![value], |all| all.iter().collect())
}

/// Every string in `value`, whatever condition it is under: `{ "types": "./x.ts", "default": "./x.js" }`.
fn leaves(value: &Value) -> Vec<&str> {
    let (mut out, mut todo) = (Vec::new(), vec![value]);
    while let Some(v) = todo.pop() {
        match v {
            Value::String(s) => out.push(s.as_str()),
            Value::Array(all) => todo.extend(all.iter().rev()),
            Value::Object(all) => todo.extend(all.values().rev()),
            _ => {}
        }
    }
    out
}

/// The one of `paths` that means `written`, and what its `*` stands for: itself, else the longest beginning.
fn meaning<'a, 'b>(
    paths: &'a [(String, Vec<Target>)],
    written: &'b str,
) -> Option<(&'a str, &'a [Target], &'b str)> {
    if let Some((key, to)) = paths.iter().find(|(key, _)| key == written && !key.contains('*')) {
        return Some((key, to, ""));
    }
    let star = |key: &str| {
        let (before, after) = key.split_once('*')?;
        let inner = written.strip_prefix(before)?.strip_suffix(after)?;
        Some((before.len(), inner))
    };
    let all = paths.iter().filter_map(|(key, to)| Some((star(key)?, key, to)));
    all.max_by_key(|((len, _), ..)| *len).map(|((_, inner), key, to)| (key.as_str(), to.as_slice(), inner))
}

impl Shortcuts {
    pub fn new(root: &Path) -> Shortcuts {
        Shortcuts { root: Some(root.to_path_buf()), ..Shortcuts::default() }
    }

    /// Whether `part` between a file's name and its ending is left out by those who import it.
    pub fn a_form(&self, part: &str) -> bool {
        self.specs.get().is_some_and(|specs| specs.iter().any(|s| s.file.forms.iter().any(|f| f == part)))
    }

    /// Where the import path `written` in the file `from` leads.
    pub fn lead(&self, from: &str, written: &str) -> Lead {
        let Some(root) = &self.root else { return Lead::Elsewhere };
        let lock = || self.leads.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lead) = lock().get(from).and_then(|all| all.get(written)) {
            return lead.clone();
        }
        let lead = self.follow(root, from, written);
        lock().entry(from.to_string()).or_default().insert(written.to_string(), lead.clone());
        lead
    }

    fn follow(&self, root: &Path, from: &str, written: &str) -> Lead {
        let Some(lang) = Lang::of_path_in(root, from) else { return Lead::Elsewhere };
        let specs = self.specs.get_or_init(|| spec::load(Some(root)).0);
        let mut specs = specs.iter().filter(|s| s.serves(lang.name()) && !s.file.shortcuts.is_empty());
        let Some(spec) = specs.next() else { return Lead::Elsewhere };
        // `./logo.svg?react` asks the bundler for more of the same file.
        let path = written.split('?').next().unwrap_or(written);
        if is_relative(path) {
            let Some(at) = join(folder_of(from), path) else { return Lead::Elsewhere };
            return self.find(spec, &at, true).unwrap_or(Lead::Gone(at));
        }
        let mut gone = None;
        for (ix, rule) in spec.file.shortcuts.iter().enumerate() {
            for declared in self.declared(spec, ix, rule, folder_of(from)).iter() {
                if let Some((key, to, inner)) = meaning(&declared.paths, path) {
                    match self.first(spec, to, inner) {
                        Some(Lead::Gone(at)) if key != "*" => drop(gone.get_or_insert(at)),
                        Some(Lead::Gone(_)) | None => {}
                        Some(lead) => return lead,
                    }
                }
                let base = declared.base.as_deref().and_then(|base| join(base, path));
                // Any path may be a library's here: only code is taken for the project's.
                if let Some(lead) = base.and_then(|at| self.find(spec, &at, false)) {
                    return lead;
                }
            }
        }
        match gone {
            Some(at) => Lead::Gone(at),
            None if spec.only_a_shortcut(path) => Lead::Unknown,
            None => Lead::Elsewhere,
        }
    }

    /// The first of `to` that is there, one that is built or only typed after all others.
    fn first(&self, spec: &Spec, to: &[Target], inner: &str) -> Option<Lead> {
        let mut gone = None;
        let mut found = Vec::new();
        for target in to {
            let Target::In(at) = target else { continue };
            let at = at.replace('*', inner);
            if at.split('/').any(|s| s == "node_modules") {
                continue;
            }
            match self.find(spec, &at, true) {
                Some(lead) => found.push(lead),
                None => drop(gone.get_or_insert(at)),
            }
        }
        let made = |lead: &Lead| matches!(lead, Lead::File { path, .. } if super::peek::is_typing(path));
        found.sort_by_key(made);
        let library = to.iter().find_map(|t| match t {
            Target::Library(name) => Some(Lead::Library(name.replace('*', inner))),
            Target::In(_) => None,
        });
        found.into_iter().next().or(library).or(gone.map(Lead::Gone))
    }

    /// The file an import path means that leads to `at`: that file, one with an ending more, or the folder's own.
    /// `any` takes a file that is no code as well, where no code is there.
    fn find(&self, spec: &Spec, at: &str, any: bool) -> Option<Lead> {
        let (folder, name) = at.rsplit_once('/').unwrap_or(("", at));
        let of = |folder: &str, file: &str| join(folder, file).unwrap_or_default();
        let index = spec.file.folder_file.as_deref();
        let lead = |folder: &str, file: &str, module: String| {
            let short =
                index.and_then(|i| module.strip_suffix(i)).filter(|m| m.is_empty() || m.ends_with('/'));
            let module = short.map_or(module.as_str(), |m| m.trim_end_matches('/')).to_string();
            Some(Lead::File { path: of(folder, file), module })
        };
        let here = self.folder(folder);
        if !name.is_empty() && here.files.contains(name) {
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            return lead(folder, name, of(folder, stem));
        }
        if !name.is_empty()
            && let Some(file) = called(&here, name, &spec.file.forms)
        {
            return lead(folder, file, at.to_string());
        }
        if name.is_empty() || here.folders.contains(name) {
            let inside = self.folder(at);
            if let Some(file) = index.and_then(|i| called(&inside, i, &spec.file.forms)) {
                return lead(at, file, at.to_string());
            }
        }
        // `./x.js` is what `x.ts` is imported as, once it is built.
        if let Some((stem, ending)) = name.rsplit_once('.')
            && spec.file.extensions.iter().any(|e| e == ending)
            && let Some(file) = called(&here, stem, &spec.file.forms)
        {
            return lead(folder, file, of(folder, stem));
        }
        let other = endings(&here, name).find(|(_, ending)| any && !name.is_empty() && !ending.contains('.'));
        other.and_then(|(file, _)| lead(folder, file, at.to_string()))
    }

    fn folder(&self, at: &str) -> Arc<Folder> {
        held(&self.folders, at.to_string(), || {
            let mut out = Folder::default();
            let dir = self.root.as_ref().and_then(|root| std::fs::read_dir(root.join(at)).ok());
            for entry in dir.into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                match std::fs::metadata(entry.path()) {
                    Ok(m) if m.is_dir() => out.folders.insert(name),
                    Ok(_) => out.files.insert(name),
                    Err(_) => continue,
                };
            }
            Arc::new(out)
        })
    }

    /// What the file of `rule` nearest to `folder` declares.
    fn declared(&self, spec: &Spec, ix: usize, rule: &ShortcutRule, folder: &str) -> Arc<Vec<Declared>> {
        held(&self.declared, (spec.file.name.clone(), ix, folder.to_string()), || {
            let mut at = folder;
            loop {
                let here = self.folder(at);
                if let Some(file) = rule.file.iter().find(|f| here.files.contains(*f)) {
                    return Arc::new(self.read(rule, &join(at, file).unwrap_or_default()));
                }
                if at.is_empty() {
                    return Arc::default();
                }
                at = folder_of(at);
            }
        })
    }

    /// What the config file `from` declares, else what each of those it is split into does.
    fn read(&self, rule: &ShortcutRule, from: &str) -> Vec<Declared> {
        let (own, others) = self.with_extended(rule, from);
        if !own.paths.is_empty() || own.base.is_some() {
            return vec![own];
        }
        others.iter().map(|other| self.with_extended(rule, other).0).collect()
    }

    /// The config file `from` with what it takes over from those it extends, and the ones it is split into.
    fn with_extended(&self, rule: &ShortcutRule, from: &str) -> (Declared, Vec<String>) {
        let (mut paths, mut base) = (None, None);
        let mut others = Vec::new();
        let (mut todo, mut seen) = (vec![from.to_string()], BTreeSet::new());
        while let Some(file) = todo.pop() {
            if !seen.insert(file.clone()) {
                continue;
            }
            let text = self.root.as_ref().and_then(|root| plain::source(&root.join(&file)));
            let Some(json) = text.as_deref().and_then(relaxed) else { continue };
            let folder = folder_of(&file);
            if let Some(all) = at(&json, &rule.map).and_then(Value::as_object).filter(|_| paths.is_none()) {
                paths = Some((folder.to_string(), all.clone()));
            }
            let own = rule.base.as_ref().and_then(|key| at(&json, key)).and_then(Value::as_str);
            if let Some(own) = own.filter(|_| base.is_none()) {
                base = self.placed(rule, from, folder, own);
            }
            // The last one it extends goes over those before it, so it is read first.
            let named =
                |key: &Option<String>| key.iter().flat_map(|key| strings(&json, key)).collect::<Vec<_>>();
            todo.extend(named(&rule.extends).iter().filter_map(|name| self.config(rule, folder, name)));
            if file == from {
                others.extend(named(&rule.parts).iter().filter_map(|name| self.config(rule, folder, name)));
            }
        }
        let (folder, all) = paths.unwrap_or_default();
        let beside = base.clone().unwrap_or(folder);
        let target = |to: &str| match rule.libraries && !is_relative(to) {
            true => Some(Target::Library(to.to_string())),
            false => self.placed(rule, from, &beside, to).map(Target::In),
        };
        let paths =
            all.iter().map(|(key, to)| (key.clone(), leaves(to).into_iter().filter_map(target).collect()));
        (Declared { paths: paths.collect(), base }, others)
    }

    /// `path` as written in a config file in `folder`, taken over by the one at `from`.
    fn placed(&self, rule: &ShortcutRule, from: &str, folder: &str, path: &str) -> Option<String> {
        match rule.own_folder.as_ref().and_then(|word| path.strip_prefix(word.as_str())) {
            Some(rest) => join(folder_of(from), rest.trim_start_matches('/')),
            None => join(folder, path),
        }
    }

    /// The config file that one in `folder` calls `name`: a path, or one a package ships.
    fn config(&self, rule: &ShortcutRule, folder: &str, name: &str) -> Option<String> {
        let mut places = Vec::new();
        let mut up = Some(folder);
        while let Some(here) = up.filter(|_| !is_relative(name)) {
            places.extend(join(here, &format!("node_modules/{name}")));
            up = (!here.is_empty()).then(|| folder_of(here));
        }
        if places.is_empty() {
            places.extend(join(folder, name));
        }
        let is_file = |at: &String| self.root.as_ref().is_some_and(|root| root.join(at).is_file());
        places.iter().find_map(|at| {
            let within = rule.file.first().and_then(|f| join(at, f));
            [Some(at.clone()), Some(format!("{at}.json")), within].into_iter().flatten().find(is_file)
        })
    }
}

/// The files of `folder` with the name `name`, each with its ending.
fn endings<'a>(folder: &'a Folder, name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let from = format!("{name}.");
    let all = folder.files.range(from.clone()..);
    all.map_while(move |f| Some((f.as_str(), f.strip_prefix(&from)?)))
}

/// The code of `folder` that is imported as `name`: `x.ts`, else a form of it such as `x.d.ts` or `x.web.ts`, and
/// not `x.test.ts` or `x.config.js`.
fn called<'a>(folder: &'a Folder, name: &str, forms: &[String]) -> Option<&'a str> {
    let form = |ending: &str| ending.rsplit('.').skip(1).all(|part| forms.iter().any(|f| f == part));
    let code =
        |(file, ending): &(&str, &str)| form(ending) && Lang::of_path(file).is_some_and(Lang::declares);
    endings(folder, name).filter(code).min_by_key(|(_, ending)| ending.matches('.').count()).map(|(f, _)| f)
}

/// The path an import statement quotes.
pub fn quoted(line: &str) -> Option<&str> {
    let open = line.find(['\'', '"', '`'])?;
    let rest = &line[open + 1..];
    rest.find(line[open..].chars().next()?).map(|end| &rest[..end])
}
