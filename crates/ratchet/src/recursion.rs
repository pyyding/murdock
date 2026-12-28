//! Every function that can call itself, directly or round a cycle, and every type that holds
//! itself, in the workspace's own source.
//!
//! A thread's stack is fixed when it starts and running past it kills the whole process: no
//! panic, no unwinding, nothing to catch. A Mac's background thread has 512 KiB, and Reach's
//! mount walk went 190 calls deep on one (2026-12-16). So recursion is allowed only where it says
//! what bounds it, which functions it goes round, and names the test that drives it deep on the
//! smallest stack (`// recursion: <what bounds it>; cycle: <a>, <b>; deep test: <name>`);
//! everything else walks a worklist.
//!
//! This is a heuristic over syntax, not a guarantee: it reads no types the compiler works out.
//! A call's receiver is typed from what the code writes down: a parameter's or a `let`'s type, a
//! field's, what a `for`, an `if let`, a `match` arm or an iterator's closure takes out of a typed
//! value, and what the standard library's containers and the workspace's own methods return. It
//! fails closed: a receiver it cannot type (an untyped closure parameter, a generic, `dyn`,
//! `impl`, what an unknown method returns) calls every method of that name in the crate, so a
//! name shared by chance is a false cycle to mark rather than a real one missed. What it still
//! misses: a function held in a value and called, a call inside a macro whose arguments are not
//! expressions, and methods reached through `Deref`. The 512 KiB stack every test runs on is there
//! for those.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use proc_macro2::{TokenStream, TokenTree};
use syn::visit::Visit;

/// The mark that lets a recursion stand.
pub const MARK: &str = "// recursion:";

/// One function or method.
#[derive(Debug)]
pub struct Func {
    pub krate: String,
    pub file: PathBuf,
    pub line: usize,
    module: Vec<String>,
    /// The type an inherent or trait impl is for, or the trait a default method is in.
    owner: Option<String>,
    /// `impl Trait for Type`'s trait, or the trait itself for a default method.
    trait_name: Option<String>,
    pub name: String,
    pub mark: Option<String>,
    /// Each call: whether it runs later (inside an `async` block or a closure kept to run after
    /// the function returns), and the closures it sits in that were handed to other functions.
    calls: Vec<(Call, bool, Vec<Via>)>,
    /// Per parameter after `self`: the function may call it before it returns (it calls it
    /// outside a kept closure, or hands it on). A closure handed to one it does not runs later.
    at_once: Vec<bool>,
    /// The generic type parameters it and its impl declare: a receiver of one is untyped.
    generics: BTreeSet<String>,
    /// It takes `self`, so `x.name()` can call it.
    takes_self: bool,
    /// Per parameter after `self`: what a closure handed there is given, where the parameter is
    /// written `impl Fn(A)`, `&dyn FnMut(A)` or a generic bound by one.
    fn_args: Vec<Option<Vec<Written>>>,
    /// What it returns, as written.
    output: Option<Written>,
    /// Index into `Scan::uses`.
    uses: usize,
}

impl Func {
    pub fn label(&self) -> String {
        match &self.owner {
            Some(o) => format!("{o}::{}", self.name),
            None => self.module.iter().chain([&self.name]).cloned().collect::<Vec<_>>().join("::"),
        }
    }
}

/// One struct or enum.
#[derive(Debug)]
pub struct Type {
    pub krate: String,
    pub file: PathBuf,
    pub line: usize,
    pub name: String,
    pub mark: Option<String>,
    module: Vec<String>,
    holds: BTreeSet<Vec<String>>,
    /// Named fields, an enum's variants' included.
    fields: HashMap<String, Written>,
    /// An enum's variants' and a tuple struct's fields by position (a tuple struct's under "").
    variants: HashMap<String, Vec<Written>>,
    /// Its generic type parameters.
    generics: BTreeSet<String>,
    uses: usize,
}

/// A closure handed to a function: the function, and which of its arguments the closure is.
#[derive(Clone, Debug)]
enum Via {
    Method(Sym, String, usize),
    Path(Vec<String>, usize),
}

#[derive(Debug)]
enum Call {
    Path(Vec<String>),
    Method { name: String, on: Sym },
}

/// A type as written, with references taken off and the pointers a call sees through (`Box`,
/// `Rc`, `Arc`): `&Vec<Box<Node>>` is `Vec<Node>`. A slice or array is `[]`, a tuple `()`, and
/// anything else (`dyn`, `impl`, a function) `?`.
#[derive(Clone, Debug, PartialEq)]
struct Written {
    path: Vec<String>,
    args: Vec<Written>,
}

impl Written {
    fn named(path: &[&str], args: Vec<Written>) -> Written {
        Written { path: path.iter().map(|s| s.to_string()).collect(), args }
    }

    fn name(&self) -> &str {
        self.path.last().map_or("?", String::as_str)
    }

    fn arg(&self, i: usize) -> Option<Written> {
        self.args.get(i).cloned()
    }

    /// The standard library's own: its methods are std's, unless the workspace implements a
    /// trait for it.
    fn is_std(&self) -> bool {
        let n = self.name();
        self.is_leaf()
            || CONTAINERS.contains(&n)
            || MAPS.contains(&n)
            || matches!(n, "()" | "Entry" | "RefCell" | "Mutex" | "RwLock" | "Cell" | "OnceCell" | "OnceLock")
    }

    /// The trait of a `dyn Trait` or `impl Trait`.
    fn dyn_trait(&self) -> Option<&str> {
        match &self.path[..] {
            [d, t] if d == "dyn" => Some(t),
            _ => None,
        }
    }

    fn is_leaf(&self) -> bool {
        LEAVES.contains(&self.name())
    }

    /// `Self` inside it, as `ty`.
    fn with_self(&self, ty: &Written) -> Written {
        if self.path == ["Self"] {
            return ty.clone();
        }
        Written { path: self.path.clone(), args: self.args.iter().map(|a| a.with_self(ty)).collect() }
    }
}

/// What a receiver's type is worked out from, once every file is read.
#[derive(Clone, Debug)]
enum Sym {
    Unknown,
    /// `self`.
    Me,
    Ty(Written),
    Field(Box<Sym>, String),
    /// What iterating, unwrapping or `?` takes out.
    Elem(Box<Sym>),
    /// `x[i]`: a map's value, a list's element.
    At(Box<Sym>),
    /// A tuple's part.
    Part(Box<Sym>, usize),
    /// An enum variant's field by position.
    Variant(Box<Sym>, String, usize),
    /// What a method called on it returns.
    Ret(Box<Sym>, String),
    /// What `Type::f(…)` returns.
    Assoc(Written, String),
    /// What the free function at this path returns.
    Call(Vec<String>),
    /// What a gpui `Entity<T>` or `WeakEntity<T>` holds: what its `update` closure is handed.
    Held(Box<Sym>),
    /// What a method of the receiver hands the closure passed as its argument `.2`, as
    /// parameter `.3`: `self.read(key, |f| …)` with `read(&self, k: Key, f: impl Fn(&dyn Forge))`.
    Param(Box<Sym>, String, usize, usize),
    /// The same for a free function.
    FnParam(Vec<String>, usize, usize),
    /// `(a, b)`.
    Tuple(Vec<Sym>),
    /// What `.map(closure)` and the like give on `.0`, the closure giving `.1`.
    Mapped(Box<Sym>, Box<Sym>, String),
}

/// What one scan found.
#[derive(Default, Debug)]
pub struct Scan {
    pub funcs: Vec<Func>,
    pub types: Vec<Type>,
    /// Per file: a name brought in by `use` → its whole path, the crate's own from its root.
    uses: Vec<HashMap<String, Vec<String>>>,
    /// Per file: the modules it takes everything from (`use super::*`).
    globs: Vec<Vec<Vec<String>>>,
    /// Modules declared `#[cfg(test)] mod name;`, by crate.
    test_mods: BTreeSet<(String, Vec<String>)>,
    /// Every module path of each crate.
    modules: BTreeMap<String, BTreeSet<Vec<String>>>,
    /// What a type of each crate dereferences to, from its `impl Deref`.
    derefs: HashMap<(String, String), Written>,
    /// Every function in the files read, tests included, by name: for the marks' deep tests.
    probes: HashMap<String, Vec<Probe>>,
    /// The functions of each crate by name.
    by_name: std::cell::OnceCell<HashMap<String, HashMap<String, Vec<usize>>>>,
    /// Each function's callees, worked out once.
    edges: std::cell::OnceCell<Vec<BTreeSet<usize>>>,
}

/// A function a mark may name as its deep test: what it calls on the smallest stack.
#[derive(Debug, Default)]
struct Probe {
    /// It is a `#[test]`.
    test: bool,
    /// It calls `on_smallest_stack`.
    smallest: bool,
    /// The functions and methods called inside the closures it hands `on_smallest_stack`.
    calls: BTreeSet<String>,
    /// Every name written inside them, types' included.
    names: BTreeSet<String>,
}

/// A cycle of functions, or of types.
#[derive(Debug)]
pub struct Cycle {
    pub members: Vec<usize>,
}

impl Scan {
    /// Read every `.rs` under each workspace member's `src` (production code; `#[cfg(test)]` is
    /// left out) and its `tests` for the deep tests. The members are `cargo metadata`'s, so a
    /// crate anywhere in the tree is read. A file that does not parse is an error: what is in it
    /// would go unread.
    pub fn workspace(root: &Path) -> Result<Scan, String> {
        let root = &root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
        let mut scan = Scan::default();
        let read =
            |file: &Path| std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()));
        let mut broken = Vec::new();
        for (krate, dir) in members(root)? {
            // Not this crate: a lint over source we write, run by hand and by the check on a main
            // thread, and `syn` under it recurses over the same nesting whatever this does.
            if krate == env!("CARGO_PKG_NAME") {
                continue;
            }
            for file in rust_files(&dir.join("src")) {
                let rel = file.strip_prefix(dir.join("src")).unwrap().to_path_buf();
                let shown = file.strip_prefix(root).unwrap_or(&file).to_path_buf();
                if let Err(e) = scan.add_file(&krate, &shown, &module_of(&rel), &read(&file)?) {
                    broken.push(e);
                }
            }
            for file in rust_files(&dir.join("tests")) {
                let shown = file.strip_prefix(root).unwrap_or(&file).to_path_buf();
                if let Err(e) = scan.add_test_names(&shown, &read(&file)?) {
                    broken.push(e);
                }
            }
        }
        if !broken.is_empty() {
            return Err(broken.join("\n"));
        }
        Ok(scan)
    }

    /// One file of crate `krate`, at module path `module`.
    pub fn add_file(
        &mut self,
        krate: &str,
        file: &Path,
        module: &[String],
        text: &str,
    ) -> Result<(), String> {
        self.add_test_names(file, text)?;
        let parsed = parse(file, text)?;
        let lines: Vec<&str> = text.lines().collect();
        let uses = self.uses.len();
        self.uses.push(HashMap::new());
        self.globs.push(Vec::new());
        let mut at = At { krate, file, lines: &lines, uses };
        self.items(&mut at, module, &parsed.items);
        Ok(())
    }

    fn add_test_names(&mut self, file: &Path, text: &str) -> Result<(), String> {
        let parsed = parse(file, text)?;
        struct Fns<'a> {
            out: &'a mut HashMap<String, Vec<Probe>>,
        }
        impl<'ast> Visit<'ast> for Fns<'_> {
            fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
                let test =
                    f.attrs.iter().any(|a| a.path().segments.last().is_some_and(|s| s.ident == "test"));
                let mut probe = Probe { test, ..Probe::default() };
                Smallest(&mut probe).visit_block(&f.block);
                self.out.entry(f.sig.ident.to_string()).or_default().push(probe);
                syn::visit::visit_item_fn(self, f);
            }
        }
        Fns { out: &mut self.probes }.visit_file(&parsed);
        Ok(())
    }

    fn items(&mut self, at: &mut At, module: &[String], items: &[syn::Item]) {
        self.modules.entry(at.krate.to_string()).or_default().insert(module.to_vec());
        for item in items {
            if let syn::Item::Use(u) = item {
                let mut out = Vec::new();
                use_paths(&u.tree, Vec::new(), &mut out);
                for (alias, path) in out {
                    let path = absolute(module, &path);
                    if alias == "*" {
                        self.globs[at.uses].push(path);
                    } else {
                        self.uses[at.uses].insert(alias, path);
                    }
                }
            }
        }
        for item in items {
            match item {
                syn::Item::Fn(f) if !test_only(&f.attrs) => {
                    let line = f.sig.fn_token.span.start().line;
                    self.func(at, module, None, None, &BTreeSet::new(), &f.sig, &f.block, line);
                }
                syn::Item::Impl(i) if !test_only(&i.attrs) => {
                    let generics = type_params(&i.generics);
                    if i.trait_
                        .as_ref()
                        .is_some_and(|(_, p, _)| p.segments.last().is_some_and(|s| s.ident == "Deref"))
                        && let Some(owner) = type_name(&i.self_ty)
                    {
                        for it in &i.items {
                            if let syn::ImplItem::Type(t) = it
                                && t.ident == "Target"
                            {
                                self.derefs.insert((at.krate.to_string(), owner.clone()), written(&t.ty));
                            }
                        }
                    }
                    let Some(owner) = type_name(&i.self_ty) else { continue };
                    let trait_name = i
                        .trait_
                        .as_ref()
                        .and_then(|(_, p, _)| p.segments.last())
                        .map(|s| s.ident.to_string());
                    for it in &i.items {
                        if let syn::ImplItem::Fn(f) = it
                            && !test_only(&f.attrs)
                        {
                            let line = f.sig.fn_token.span.start().line;
                            self.func(
                                at,
                                module,
                                Some(owner.clone()),
                                trait_name.clone(),
                                &generics,
                                &f.sig,
                                &f.block,
                                line,
                            );
                        }
                    }
                }
                syn::Item::Trait(t) if !test_only(&t.attrs) => {
                    let owner = t.ident.to_string();
                    let generics = type_params(&t.generics);
                    for it in &t.items {
                        let syn::TraitItem::Fn(f) = it else { continue };
                        if let Some(block) = &f.default {
                            let line = f.sig.fn_token.span.start().line;
                            self.func(
                                at,
                                module,
                                Some(owner.clone()),
                                Some(owner.clone()),
                                &generics,
                                &f.sig,
                                block,
                                line,
                            );
                        }
                    }
                }
                syn::Item::Mod(m) if test_only(&m.attrs) => {
                    let mut path = module.to_vec();
                    path.push(m.ident.to_string());
                    self.test_mods.insert((at.krate.to_string(), path));
                }
                syn::Item::Mod(m) => {
                    if let Some((_, inner)) = &m.content {
                        let mut path = module.to_vec();
                        path.push(m.ident.to_string());
                        self.items(at, &path, inner);
                    }
                }
                syn::Item::Struct(s) if !test_only(&s.attrs) => {
                    let mut shape = Shape::default();
                    shape.fields(&s.fields, "");
                    shape.generics = type_params(&s.generics);
                    self.ty(at, module, &s.ident, shape, s.struct_token.span.start().line);
                }
                syn::Item::Enum(e) if !test_only(&e.attrs) => {
                    let mut shape = Shape::default();
                    for v in &e.variants {
                        shape.fields(&v.fields, &v.ident.to_string());
                    }
                    shape.generics = type_params(&e.generics);
                    self.ty(at, module, &e.ident, shape, e.enum_token.span.start().line);
                }
                _ => {}
            }
        }
    }

    fn ty(&mut self, at: &At, module: &[String], ident: &syn::Ident, shape: Shape, line: usize) {
        self.types.push(Type {
            krate: at.krate.to_string(),
            file: at.file.to_path_buf(),
            line,
            name: ident.to_string(),
            mark: mark_above(at.lines, line),
            module: module.to_vec(),
            holds: shape.holds,
            fields: shape.named,
            variants: shape.positional,
            generics: shape.generics,
            uses: at.uses,
        });
    }

    /// The module `head` names from `module`: through a `use`, from here, or from the crate's root.
    fn module_named(
        &self,
        uses: usize,
        module: &[String],
        head: &[String],
        mods: Option<&BTreeSet<Vec<String>>>,
    ) -> Option<Vec<String>> {
        let first = &head[0];
        let mut whole: Vec<String> = match self.uses[uses].get(first) {
            Some(p) => p.clone(),
            None => absolute(module, std::slice::from_ref(first)),
        };
        whole.extend(head[1..].iter().cloned());
        let candidates = [whole, module.iter().chain(head).cloned().collect(), head.to_vec()];
        candidates.into_iter().find(|m| mods.is_some_and(|mods| mods.contains(m)))
    }

    fn in_tests(&self, krate: &str, module: &[String]) -> bool {
        (1..=module.len()).any(|n| self.test_mods.contains(&(krate.to_string(), module[..n].to_vec())))
    }

    #[allow(clippy::too_many_arguments)]
    fn func(
        &mut self,
        at: &mut At,
        module: &[String],
        owner: Option<String>,
        trait_name: Option<String>,
        outer: &BTreeSet<String>,
        sig: &syn::Signature,
        block: &syn::Block,
        line: usize,
    ) {
        let mut calls = Vec::new();
        let mut nested = Vec::new();
        let mut locals = BTreeSet::new();
        Locals(&mut locals).visit_signature(sig);
        Locals(&mut locals).visit_block(block);
        let mut called = BTreeSet::new();
        CalledLocals(&mut called).visit_block(block);
        let mut v = Calls {
            calls: &mut calls,
            nested: &mut nested,
            locals: &locals,
            called: &called,
            env: HashMap::new(),
            later: 0,
            kept: false,
            handed: None,
            via: Vec::new(),
            via_next: None,
            used_now: BTreeSet::new(),
        };
        for input in &sig.inputs {
            if let syn::FnArg::Typed(t) = input {
                v.bind(&t.pat, Sym::Ty(written(&t.ty)));
            }
        }
        v.visit_block(block);
        let used_now = std::mem::take(&mut v.used_now);
        let at_once = sig
            .inputs
            .iter()
            .filter_map(|i| match i {
                syn::FnArg::Typed(t) => Some(match &*t.pat {
                    syn::Pat::Ident(id) => used_now.contains(&id.ident.to_string()),
                    _ => true,
                }),
                syn::FnArg::Receiver(_) => None,
            })
            .collect();
        let mut generics = outer.clone();
        generics.extend(type_params(&sig.generics));
        let bounds = fn_bounds(&sig.generics);
        let fn_args = sig
            .inputs
            .iter()
            .filter_map(|i| match i {
                syn::FnArg::Typed(t) => Some(closure_args(&t.ty, &bounds)),
                syn::FnArg::Receiver(_) => None,
            })
            .collect();
        let output = match &sig.output {
            syn::ReturnType::Type(_, t) => Some(written(t)),
            syn::ReturnType::Default => None,
        };
        self.funcs.push(Func {
            krate: at.krate.to_string(),
            file: at.file.to_path_buf(),
            line,
            module: module.to_vec(),
            owner,
            trait_name,
            name: sig.ident.to_string(),
            mark: mark_above(at.lines, line),
            calls,
            generics,
            takes_self: sig.receiver().is_some(),
            fn_args,
            at_once,
            output,
            uses: at.uses,
        });
        // A function inside a body is one more of its module's.
        for f in nested {
            let line = f.sig.fn_token.span.start().line;
            self.func(at, module, None, None, &BTreeSet::new(), &f.sig, &f.block, line);
        }
    }

    /// The crate's types by name, which is all a receiver's written type gives.
    fn type_named(&self, krate: &str, name: &str) -> Vec<&Type> {
        self.types.iter().filter(|t| t.krate == krate && t.name == name).collect()
    }

    /// What `sym` is, inside `f`: `None` when nothing in the code says (an untyped closure
    /// parameter, a generic, what an unknown method returns), and `!` when it is known to be the
    /// standard library's and to hold none of the workspace's types (a `String`'s `trim()`).
    fn eval(&self, f: &Func, sym: &Sym) -> Option<Written> {
        let k = f.krate.as_str();
        let w = match sym {
            Sym::Unknown => return None,
            Sym::Me => return f.owner.as_deref().map(|o| Written::named(&[o], vec![])),
            Sym::Ty(w) => match &f.owner {
                Some(o) => w.with_self(&Written::named(&[o], vec![])),
                None => w.clone(),
            },
            Sym::Field(of, name) => {
                let w = self.eval(f, of)?;
                if w.name() == "()" {
                    return name.parse::<usize>().ok().and_then(|i| w.arg(i));
                }
                if w.is_std() {
                    return Some(foreign());
                }
                // A type of this crate, else of another of the workspace's; anything else's fields
                // are not read, so what one holds is unknown.
                let field =
                    self.type_named(k, w.name()).iter().find_map(|t| t.fields.get(name)).or_else(|| {
                        self.types.iter().filter(|t| t.name == w.name()).find_map(|t| t.fields.get(name))
                    });
                field?.with_self(&w)
            }
            Sym::Elem(of) => {
                let w = self.eval(f, of)?;
                if w.is_leaf() {
                    return Some(foreign());
                }
                element(&w)?
            }
            Sym::At(of) => {
                let w = self.eval(f, of)?;
                if w.is_leaf() {
                    return Some(foreign());
                }
                if MAPS.contains(&w.name()) { w.arg(1) } else { element(&w) }?
            }
            Sym::Tuple(parts) => Written::named(
                &["()"],
                parts.iter().map(|p| self.eval(f, p).unwrap_or_else(unknown)).collect(),
            ),
            Sym::Mapped(of, body, method) => {
                let w = self.eval(f, of)?;
                let gives = self.eval(f, body);
                let one = matches!(w.name(), "Option" | "Result");
                let kind = if one { w.name() } else { "[]" };
                let item = match method.as_str() {
                    "map" => gives,
                    "and_then" if one => return gives,
                    _ => gives.and_then(|g| if g.is_leaf() { Some(foreign()) } else { element(&g) }),
                };
                let kind = if method == "find_map" { "Option" } else { kind };
                Written::named(&[kind], vec![item.unwrap_or_else(unknown)])
            }
            Sym::Part(of, i) => {
                if let Sym::Tuple(parts) = &**of {
                    return self.eval(f, parts.get(*i)?);
                }
                let w = self.eval(f, of)?;
                if w.is_leaf() {
                    return Some(foreign());
                }
                (w.name() == "()").then(|| w.arg(*i)).flatten()?
            }
            Sym::Variant(of, variant, i) => {
                let w = self.eval(f, of)?;
                let mut types = self.type_named(k, w.name());
                if types.is_empty() {
                    types = self.types.iter().filter(|t| t.name == w.name()).collect();
                }
                types.iter().find_map(|t| t.variants.get(variant)?.get(*i)).map(|x| x.with_self(&w))?
            }
            Sym::Ret(of, method) => {
                let w = self.eval(f, of)?;
                self.returns(k, &w, method)?
            }
            Sym::Assoc(ty, method) => {
                let w = self.eval(f, &Sym::Ty(ty.clone()))?;
                self.returns(k, &w, method)?
            }
            Sym::Param(of, method, arg, param) => {
                let w = self.eval(f, of)?;
                let found = self.named(k, method).iter().find_map(|&i| {
                    let g = &self.funcs[i];
                    (g.owner.as_deref() == Some(w.name()))
                        .then(|| g.fn_args.get(*arg)?.as_ref()?.get(*param).cloned())
                        .flatten()
                })?;
                found.with_self(&w)
            }
            Sym::FnParam(path, arg, param) => self
                .resolve(f, path)
                .into_iter()
                .find_map(|i| self.funcs[i].fn_args.get(*arg)?.as_ref()?.get(*param).cloned())?,
            Sym::Held(of) => {
                let w = self.eval(f, of)?;
                return matches!(w.name(), "Entity" | "WeakEntity").then(|| w.arg(0)).flatten();
            }
            Sym::Call(path) => {
                let to = self.resolve(f, path);
                if to.is_empty() {
                    // std's own functions that give back std's own values (`fs::metadata`).
                    let full = match self.uses[f.uses].get(&path[0]) {
                        Some(p) => p.iter().chain(&path[1..]).cloned().collect(),
                        None => path.clone(),
                    };
                    let std = matches!(full.first().map(String::as_str), Some("std" | "core" | "alloc"));
                    let module = full.get(1).map_or("", String::as_str);
                    return (std && STD_PLAIN.contains(&module)).then(foreign);
                }
                to.iter().find_map(|&i| self.funcs[i].output.clone()).unwrap_or_else(foreign)
            }
        };
        // A generic parameter says nothing of which method a call reaches; `dyn Trait` and
        // `impl Trait` say the trait (`Written::dyn_trait`).
        (w.name() != "?" && !f.generics.contains(w.name())).then_some(w)
    }

    /// `w` is std's or another crate's, and so is everything it holds.
    fn holds_nothing_of_ours(&self, krate: &str, w: &Written) -> bool {
        w.name() != "?"
            && w.dyn_trait().is_none()
            && (w.is_std() || self.type_named(krate, w.name()).is_empty())
            && w.args.iter().all(|a| self.holds_nothing_of_ours(krate, a))
    }

    /// What calling `method` on a `w` gives: `None` when that is not known.
    fn returns(&self, krate: &str, w: &Written, method: &str) -> Option<Written> {
        let name = w.name();
        if w.is_leaf() {
            return Some(foreign());
        }
        if CONTAINERS.contains(&name) || MAPS.contains(&name) {
            let map = MAPS.contains(&name);
            let maybe =
                |x: Option<Written>| Some(Written::named(&["Option"], vec![x.unwrap_or_else(unknown)]));
            return match method {
                "new" | "with_capacity" | "default" | "from" | "from_iter" => Some(w.clone()),
                "entry" if map => Some(Written::named(&["Entry"], w.args.clone())),
                "iter" | "iter_mut" | "into_iter" | "as_ref" | "as_mut" | "as_deref" | "as_deref_mut"
                | "as_slice" | "as_mut_slice" | "clone" | "cloned" | "copied" | "rev" | "skip" | "take"
                | "filter" | "peekable" | "chain" | "by_ref" | "drain" | "ok" | "to_vec" | "skip_while"
                | "take_while" | "step_by" | "inspect" | "collect" | "or" | "or_else" | "xor" => {
                    Some(w.clone())
                }
                "values" | "values_mut" | "into_values" if map => {
                    Some(Written::named(&["[]"], w.arg(1).into_iter().collect()))
                }
                "keys" | "into_keys" if map => Some(Written::named(&["[]"], w.arg(0).into_iter().collect())),
                "get" | "get_mut" | "remove" if map => maybe(w.arg(1)),
                "enumerate" => {
                    let item = element(w).unwrap_or_else(unknown);
                    Some(Written::named(
                        &["[]"],
                        vec![Written::named(&["()"], vec![Written::named(&["usize"], vec![]), item])],
                    ))
                }
                "first" | "last" | "get" | "get_mut" | "first_mut" | "last_mut" | "front" | "back"
                | "front_mut" | "back_mut" | "next" | "next_back" | "pop" | "pop_front" | "pop_back"
                | "peek" | "peek_mut" | "find" | "max" | "min" | "max_by_key" | "min_by_key" | "max_by"
                | "min_by" | "nth" | "nth_back" | "reduce" => maybe(element(w)),
                "unwrap" | "expect" | "unwrap_or" | "unwrap_or_default" | "unwrap_or_else" | "remove"
                | "swap_remove" | "unwrap_unchecked" => element(w),
                // What the closure makes is not read.
                "map" | "filter_map" | "flat_map" | "flatten" | "and_then" | "zip" | "map_while" | "scan"
                | "windows" | "chunks" | "chunks_exact" | "chunk_by" | "group_by" => {
                    Some(Written::named(&[if map { "[]" } else { name }], vec![unknown()]))
                }
                "len"
                | "is_empty"
                | "contains"
                | "contains_key"
                | "is_some"
                | "is_none"
                | "is_ok"
                | "is_err"
                | "count"
                | "sum"
                | "product"
                | "position"
                | "rposition"
                | "any"
                | "all"
                | "starts_with"
                | "ends_with"
                | "binary_search"
                | "capacity"
                | "push"
                | "push_back"
                | "push_front"
                | "insert"
                | "extend"
                | "clear"
                | "truncate"
                | "sort"
                | "sort_by"
                | "sort_by_key"
                | "sort_unstable"
                | "sort_unstable_by"
                | "sort_unstable_by_key"
                | "retain"
                | "retain_mut"
                | "dedup"
                | "reverse"
                | "join"
                | "concat"
                | "is_some_and"
                | "is_none_or"
                | "is_ok_and"
                | "for_each" => Some(foreign()),
                _ => None,
            };
        }
        match (name, method) {
            ("Entity", "read") => return w.arg(0),
            ("Entity", "downgrade") => return Some(Written::named(&["WeakEntity"], w.args.clone())),
            ("WeakEntity", "upgrade") => {
                return Some(Written::named(&["Option"], vec![Written::named(&["Entity"], w.args.clone())]));
            }
            _ => {}
        }
        if name == "Entry" {
            return match method {
                "or_default" | "or_insert" | "or_insert_with" | "or_insert_with_key" => w.arg(1),
                "key" => w.arg(0),
                _ => None,
            };
        }
        if matches!(name, "RefCell" | "Mutex" | "RwLock" | "Cell" | "OnceCell" | "OnceLock") {
            return match method {
                "borrow" | "borrow_mut" | "get_mut" | "into_inner" | "get" => w.arg(0),
                "lock" | "read" | "write" | "try_lock" => Some(Written::named(&["Result"], w.args.clone())),
                _ => None,
            };
        }
        if matches!(method, "clone" | "to_owned" | "as_ref" | "as_mut" | "borrow" | "borrow_mut") {
            return Some(w.clone());
        }
        if let Some(out) = self
            .funcs
            .iter()
            .filter(|g| g.krate == krate && g.owner.as_deref() == Some(name) && g.name == method)
            .find_map(|g| g.output.as_ref().map(|o| o.with_self(w)))
        {
            return Some(out);
        }
        if let Some(target) = self.derefs.get(&(krate.to_string(), name.to_string())) {
            return self.returns(krate, &target.with_self(w), method);
        }
        // The standard traits' answers, which hold nothing of the workspace's.
        if matches!(
            method,
            "to_string" | "len" | "is_empty" | "eq" | "ne" | "cmp" | "partial_cmp" | "hash" | "fmt"
        ) {
            return Some(foreign());
        }
        // Another crate's type with nothing generic in it, like `Command` or `thread::Builder`: a
        // method on it gives another of its own, as a builder does, or something of no workspace
        // type, which nothing it holds can be.
        (w.dyn_trait().is_none()
            && self.type_named(krate, name).is_empty()
            && !w.is_std()
            && w.args.iter().all(|a| self.holds_nothing_of_ours(krate, a)))
        .then(|| w.clone())
    }

    /// Each function's callees.
    fn edges(&self) -> &[BTreeSet<usize>] {
        self.edges.get_or_init(|| self.funcs.iter().map(|f| self.callees(f)).collect())
    }

    /// The functions of `krate` called `name`.
    fn named(&self, krate: &str, name: &str) -> &[usize] {
        let all = self.by_name.get_or_init(|| {
            let mut all: HashMap<String, HashMap<String, Vec<usize>>> = HashMap::new();
            for (i, f) in self.funcs.iter().enumerate() {
                all.entry(f.krate.clone()).or_default().entry(f.name.clone()).or_default().push(i);
            }
            all
        });
        all.get(krate).and_then(|n| n.get(name)).map_or(&[], Vec::as_slice)
    }

    /// The crate's functions called `name` that `pick` keeps.
    fn of(&self, krate: &str, name: &str, pick: &dyn Fn(&Func) -> bool) -> Vec<usize> {
        self.named(krate, name).iter().copied().filter(|&i| pick(&self.funcs[i])).collect()
    }

    fn free(&self, krate: &str, module: &[String], name: &str) -> Vec<usize> {
        self.of(krate, name, &|g| g.owner.is_none() && g.module == module)
    }

    /// The free functions a path called inside `f` names.
    fn resolve(&self, f: &Func, path: &[String]) -> Vec<usize> {
        let k = f.krate.as_str();
        let (name, head) = path.split_last().unwrap();
        if head.is_empty() {
            if let Some(full) = self.uses[f.uses].get(name) {
                let (n, m) = full.split_last().unwrap();
                return self.free(k, m, n);
            }
            return match self.free(k, &f.module, name) {
                hit if !hit.is_empty() => hit,
                _ => self.globs[f.uses].iter().flat_map(|g| self.free(k, g, name)).collect(),
            };
        }
        match self.module_named(f.uses, &f.module, head, self.modules.get(&f.krate)) {
            Some(m) => self.free(k, &m, name),
            None => Vec::new(),
        }
    }

    /// What `f` calls at once: a call that runs later is not among them.
    fn callees(&self, f: &Func) -> BTreeSet<usize> {
        if self.in_tests(&f.krate, &f.module) {
            return BTreeSet::new();
        }
        let of = |name: &str, pick: &dyn Fn(&Func) -> bool| self.of(&f.krate, name, pick);
        // What `x.name()` can call: a function that takes `self`.
        let method = |name: &str, pick: &dyn Fn(&Func) -> bool| of(name, &|g| g.takes_self && pick(g));
        let inherent = |ty: &str, name: &str| -> Vec<usize> {
            let all = of(name, &|g| g.owner.as_deref() == Some(ty));
            // An inherent method is found before a trait's of the same name, as Rust does:
            // `impl Document for Review { fn parse(..) { Review::parse(..) } }` calls the other.
            let own: Vec<usize> =
                all.iter().copied().filter(|&i| self.funcs[i].trait_name.is_none()).collect();
            if own.is_empty() { all } else { own }
        };
        let by_trait = |t: &str, name: &str| of(name, &|g| g.trait_name.as_deref() == Some(t));
        // A method of a value whose type is named but has no method of that name of its own: a
        // workspace trait's default body of that name, or a blanket impl's (`impl<T> X for T`).
        let given = |name: &str| -> Vec<usize> {
            method(name, &|g| {
                g.owner.as_ref().is_some_and(|o| g.trait_name.as_ref() == Some(o) || g.generics.contains(o))
            })
        };
        let mut now = BTreeSet::new();
        for (call, later, via) in &f.calls {
            if *later || via.iter().any(|v| self.runs_later(f, v)) {
                continue;
            }
            let to: Vec<usize> = match call {
                Call::Method { name, on: Sym::Me } => self.own(f, name, &inherent, &by_trait),
                // A wrapper handing a call on to what it wraps: the trait's implementations that
                // are not wrappers themselves. A wrapper wrapped in another is as deep as the
                // wrappers built, which no call says.
                Call::Method { name, .. } if self.delegates(f, call) => {
                    let t = f.trait_name.as_deref().unwrap_or_default();
                    by_trait(t, name).into_iter().filter(|&i| !self.wraps(&self.funcs[i])).collect()
                }
                Call::Method { name, on } => match self.eval(f, on) {
                    // Untyped: any method of the name (fails closed), but for the names the
                    // standard library's own types answer everywhere.
                    None if STD_METHODS.contains(&name.as_str()) => Vec::new(),
                    None => method(name, &|g| g.owner.is_some()),
                    // `dyn Trait`, `impl Trait`: the trait's implementations of it.
                    Some(w) if w.dyn_trait().is_some() => {
                        let t = w.dyn_trait().unwrap();
                        method(name, &|g| g.trait_name.as_deref() == Some(t))
                    }
                    Some(w) => {
                        // Through `Deref` as far as it goes, as a method call does.
                        let mut at = w;
                        let mut hit = inherent(at.name(), name);
                        for _ in 0..4 {
                            let Some(next) = self.derefs.get(&(f.krate.clone(), at.name().to_string()))
                            else {
                                break;
                            };
                            if !hit.is_empty() {
                                break;
                            }
                            at = next.with_self(&at);
                            hit = inherent(at.name(), name);
                        }
                        if hit.is_empty() { given(name) } else { hit }
                    }
                },
                Call::Path(path) => {
                    let (name, head) = path.split_last().unwrap();
                    if head == ["Self"] {
                        self.own(f, name, &inherent, &by_trait)
                    } else if head.last().is_some_and(|l| l.starts_with(char::is_uppercase)) {
                        // `Type::f`, `module::Type::f`: by the type's name.
                        let last = head.last().unwrap();
                        let ty = self.uses[f.uses].get(last).and_then(|p| p.last()).unwrap_or(last);
                        inherent(ty, name)
                    } else {
                        self.resolve(f, path)
                    }
                }
            };
            now.extend(to);
        }
        now
    }

    /// `call`, inside `f`, hands `f`'s call on to what `f`'s type wraps: `f` is a trait method
    /// of a type holding a `dyn` or a generic, and calls the method of its own name on a value
    /// it cannot type, as `Cached` does with `self.read(.., |f| f.get_pr(id))`.
    fn delegates(&self, f: &Func, call: &Call) -> bool {
        let Call::Method { name, on } = call else { return false };
        if name != &f.name || f.trait_name.is_none() || matches!(on, Sym::Me) {
            return false;
        }
        let Some(owner) = &f.owner else { return false };
        let wrapper = self.type_named(&f.krate, owner).iter().any(|t| {
            t.fields.values().any(|w| {
                let w = written_open(w);
                w.name() == "?" || w.dyn_trait().is_some() || t.generics.contains(w.name())
            })
        });
        wrapper && self.eval(f, on).is_none_or(|w| w.dyn_trait().is_some())
    }

    /// `f` is a wrapper's method: it hands the call on to what it wraps.
    fn wraps(&self, f: &Func) -> bool {
        f.calls.iter().any(|(c, ..)| self.delegates(f, c))
    }

    /// The function a closure is handed to (`via`, inside `f`) is the workspace's and calls that
    /// parameter only from a closure it keeps: the closure runs after it returns.
    fn runs_later(&self, f: &Func, via: &Via) -> bool {
        let (to, arg) = match via {
            Via::Path(path, arg) => (self.resolve(f, path), *arg),
            Via::Method(on, method, arg) => {
                let Some(w) = (match on {
                    Sym::Me => f.owner.as_deref().map(|o| Written::named(&[o], vec![])),
                    _ => self.eval(f, on),
                }) else {
                    return false;
                };
                let to: Vec<usize> = self
                    .named(&f.krate, method)
                    .iter()
                    .copied()
                    .filter(|&i| self.funcs[i].owner.as_deref() == Some(w.name()))
                    .collect();
                (to, *arg)
            }
        };
        !to.is_empty() && to.iter().all(|&i| self.funcs[i].at_once.get(arg) == Some(&false))
    }

    /// `self.name()` or `Self::name()` inside `f`.
    fn own(
        &self,
        f: &Func,
        name: &str,
        inherent: &dyn Fn(&str, &str) -> Vec<usize>,
        by_trait: &dyn Fn(&str, &str) -> Vec<usize>,
    ) -> Vec<usize> {
        let Some(o) = &f.owner else { return Vec::new() };
        let mut out = inherent(o, name);
        // A trait's default method, or every implementation of the trait's own.
        if let Some(t) = &f.trait_name
            && (out.is_empty() || o == t)
        {
            out.extend(by_trait(t, name));
        }
        out
    }

    /// Every cycle of calls made at once: a function that calls itself, or a ring of them. A
    /// call inside an `async` block or a closure kept to run later (`cx.spawn`, `cx.listener`,
    /// `on_click`, a `let` never called) is left out: the stack unwinds before it runs, so a ring
    /// through one grows no stack.
    pub fn call_cycles(&self) -> Vec<Cycle> {
        cycles(self.edges())
    }

    /// Every type that holds itself, directly or round a ring, owned or borrowed: its drop,
    /// clone, compare, debug and serde all recurse as deep as the value is.
    pub fn type_cycles(&self) -> Vec<Cycle> {
        let mut named: HashMap<(&str, &[String], &str), Vec<usize>> = HashMap::new();
        for (i, t) in self.types.iter().enumerate() {
            named.entry((&t.krate, &t.module, &t.name)).or_default().push(i);
        }
        // A name is the type of that name in the same module, else the one a `use` brings in,
        // else one in a module taken whole; anything else is the standard library's or a
        // generic parameter.
        let edges: Vec<BTreeSet<usize>> = self
            .types
            .iter()
            .map(|t| {
                if self.in_tests(&t.krate, &t.module) {
                    return BTreeSet::new();
                }
                let k = t.krate.as_str();
                let mut out = BTreeSet::new();
                let mods = self.modules.get(k);
                for path in &t.holds {
                    let (h, head) = path.split_last().unwrap();
                    if !head.is_empty() {
                        let Some(m) = self.module_named(t.uses, &t.module, head, mods) else { continue };
                        out.extend(named.get(&(k, m.as_slice(), h.as_str())).into_iter().flatten());
                    } else if let Some(hit) = named.get(&(k, t.module.as_slice(), h.as_str())) {
                        out.extend(hit);
                    } else if let Some(full) = self.uses[t.uses].get(h) {
                        let (n, m) = full.split_last().unwrap();
                        out.extend(named.get(&(k, m, n.as_str())).into_iter().flatten());
                    } else {
                        for g in &self.globs[t.uses] {
                            out.extend(named.get(&(k, g.as_slice(), h.as_str())).into_iter().flatten());
                        }
                    }
                }
                out
            })
            .collect();
        cycles(&edges)
    }

    /// What a member is called in a mark's `cycle:` list.
    pub fn member_label(&self, i: usize, types: bool) -> String {
        if types { self.types[i].name.clone() } else { self.funcs[i].label() }
    }

    fn member_name(&self, i: usize, types: bool) -> &str {
        if types { &self.types[i].name } else { &self.funcs[i].name }
    }

    pub fn member_mark(&self, i: usize, types: bool) -> Option<&str> {
        if types { self.types[i].mark.as_deref() } else { self.funcs[i].mark.as_deref() }
    }

    /// Whether the marks on a cycle stand: each lists exactly its members, and says how it is
    /// bounded with a deep test that drives one of them on the smallest stack.
    pub fn verdict(&self, cycle: &Cycle, types: bool) -> Result<String, String> {
        let members: BTreeSet<String> = cycle.members.iter().map(|&i| self.member_label(i, types)).collect();
        let marked: Vec<(usize, &str)> =
            cycle.members.iter().filter_map(|&i| Some((i, self.member_mark(i, types)?))).collect();
        let Some(&(_, first)) = marked.first() else {
            return Err(format!("no `{MARK}` mark"));
        };
        for &(i, mark) in &marked {
            let listed = listed(mark).unwrap_or_else(|| BTreeSet::from([self.member_label(i, types)]));
            if listed != members {
                return Err(format!(
                    "the mark on `{}` names the cycle {}; it is now {}",
                    self.member_label(i, types),
                    names(&listed),
                    names(&members)
                ));
            }
        }
        self.deep_test_ok(first, cycle, types).map(|()| first.to_string())
    }

    /// A mark's deep test: a `#[test]` of that name hands `work::on_smallest_stack` a closure
    /// that calls a member, or a function the call graph says reaches one (for a type: names it).
    fn deep_test_ok(&self, mark: &str, cycle: &Cycle, types: bool) -> Result<(), String> {
        let Some(test) = part(mark, "deep test:") else {
            return Err("the mark names no `deep test: <fn>`".into());
        };
        let test = test.trim_end_matches('.');
        let Some(probes) = self.probes.get(test) else {
            return Err(format!("no fn `{test}`"));
        };
        let tests: Vec<&Probe> = probes.iter().filter(|p| p.test).collect();
        if tests.is_empty() {
            return Err(format!("`{test}` is not a #[test]"));
        }
        let smallest: Vec<&&Probe> = tests.iter().filter(|p| p.smallest).collect();
        if smallest.is_empty() {
            return Err(format!("`{test}` does not run on `work::on_smallest_stack`"));
        }
        let names: Vec<&str> = cycle.members.iter().map(|&i| self.member_name(i, types)).collect();
        let drives = |p: &Probe| {
            if types {
                return names.iter().any(|n| p.names.contains(*n));
            }
            let calls = self.edges();
            let mut seen: BTreeSet<usize> = self
                .funcs
                .iter()
                .enumerate()
                .filter(|(_, f)| p.calls.contains(&f.name))
                .map(|(i, _)| i)
                .collect();
            let mut todo: Vec<usize> = seen.iter().copied().collect();
            while let Some(i) = todo.pop() {
                if cycle.members.contains(&i) {
                    return true;
                }
                todo.extend(calls[i].iter().copied().filter(|&j| seen.insert(j)));
            }
            false
        };
        if smallest.iter().any(|p| drives(p)) {
            return Ok(());
        }
        Err(format!(
            "`{test}` calls none of {}, nor anything that reaches one, inside `on_smallest_stack`",
            names.join(", ")
        ))
    }

    /// Marked functions and types that are in no cycle: a mark left behind.
    pub fn stale_marks(&self, func_cycles: &[Cycle], type_cycles: &[Cycle]) -> Vec<String> {
        let funcs: BTreeSet<usize> = func_cycles.iter().flat_map(|c| c.members.iter().copied()).collect();
        let types: BTreeSet<usize> = type_cycles.iter().flat_map(|c| c.members.iter().copied()).collect();
        let f = self.funcs.iter().enumerate().filter(|(i, f)| f.mark.is_some() && !funcs.contains(i));
        let t = self.types.iter().enumerate().filter(|(i, t)| t.mark.is_some() && !types.contains(i));
        f.map(|(_, f)| format!("{}:{} {}", f.file.display(), f.line, f.label()))
            .chain(t.map(|(_, t)| format!("{}:{} type {}", t.file.display(), t.line, t.name)))
            .collect()
    }
}

/// A mark's `cycle: a, b` list, if it has one.
fn listed(mark: &str) -> Option<BTreeSet<String>> {
    part(mark, "cycle:").map(|l| l.split(',').map(|m| m.trim().trim_end_matches('.').to_string()).collect())
}

/// The `key` part of a mark (`; `-separated).
fn part<'a>(mark: &'a str, key: &str) -> Option<&'a str> {
    mark.split(';').map(str::trim).find_map(|p| p.strip_prefix(key)).map(str::trim)
}

fn names(set: &BTreeSet<String>) -> String {
    set.iter().cloned().collect::<Vec<_>>().join(", ")
}

/// A type that is not known: a call on it may reach any method of its name.
fn unknown() -> Written {
    Written::named(&["?"], vec![])
}

/// A type known to be the standard library's that holds none of the workspace's: no call on it
/// reaches the workspace, unless the workspace implements a trait for it.
fn foreign() -> Written {
    Written::named(&["!"], vec![])
}

/// What iterating, unwrapping or `?` on a `w` gives.
fn element(w: &Written) -> Option<Written> {
    if MAPS.contains(&w.name()) {
        return Some(Written::named(&["()"], vec![w.arg(0)?, w.arg(1)?]));
    }
    CONTAINERS.contains(&w.name()).then(|| w.arg(0)).flatten()
}

const CONTAINERS: &[&str] = &[
    "Option",
    "Result",
    "Vec",
    "VecDeque",
    "BTreeSet",
    "HashSet",
    "IndexSet",
    "BinaryHeap",
    "LinkedList",
    "[]",
    "SmallVec",
];
const MAPS: &[&str] = &["HashMap", "BTreeMap", "IndexMap"];
/// The standard library's types that hold no other type.
const LEAVES: &[&str] = &[
    "!",
    "String",
    "str",
    "Path",
    "PathBuf",
    "OsStr",
    "OsString",
    "bool",
    "char",
    "u8",
    "u16",
    "u32",
    "u64",
    "u128",
    "usize",
    "i8",
    "i16",
    "i32",
    "i64",
    "i128",
    "isize",
    "f32",
    "f64",
    "Duration",
    "Instant",
    "SystemTime",
    "Ordering",
];

/// Methods whose result is what their closure gives (`map`), or what that holds (the rest).
const MAPPED: &[&str] = &["map", "flat_map", "filter_map", "find_map", "and_then"];

/// gpui's `Entity` methods that hand their closure what the entity holds, at once.
const HELD: &[&str] = &["update", "update_in", "read_with"];

/// std's modules whose free functions give back std's own values, holding nothing of ours.
const STD_PLAIN: &[&str] =
    &["fs", "env", "io", "process", "path", "time", "net", "thread", "char", "str", "fmt"];

/// Methods the standard library's types have everywhere: on a receiver it cannot type, one of
/// these is taken to be std's, not every workspace method of the name. Without this every
/// `x.get(…)` on an untyped `x` reaches every `get` in the crate, and the crate is one cycle.
const STD_METHODS: &[&str] = &[
    "all",
    "and_then",
    "any",
    "append",
    "arg",
    "args",
    "as_mut",
    "as_ref",
    "as_slice",
    "as_str",
    "borrow",
    "borrow_mut",
    "bytes",
    "chain",
    "chars",
    "clear",
    "clone",
    "cloned",
    "cmp",
    "collect",
    "contains",
    "contains_key",
    "context",
    "copied",
    "count",
    "current_dir",
    "dedup",
    "display",
    "drain",
    "ends_with",
    "entry",
    "enumerate",
    "env",
    "eq",
    "err",
    "exists",
    "expect",
    "extend",
    "extension",
    "file_name",
    "filter",
    "filter_map",
    "find",
    "find_map",
    "first",
    "flat_map",
    "flatten",
    "flush",
    "fmt",
    "for_each",
    "get",
    "get_mut",
    "hash",
    "insert",
    "into",
    "into_inner",
    "into_iter",
    "is_dir",
    "is_empty",
    "is_file",
    "is_none",
    "is_some",
    "iter",
    "iter_mut",
    "join",
    "keys",
    "last",
    "len",
    "lines",
    "load",
    "lock",
    "map",
    "map_err",
    "max",
    "min",
    "next",
    "ok",
    "output",
    "parent",
    "parse",
    "position",
    "pop",
    "push",
    "push_str",
    "read",
    "read_to_string",
    "recv",
    "remove",
    "replace",
    "retain",
    "rev",
    "send",
    "skip",
    "sort",
    "split",
    "spawn",
    "starts_with",
    "status",
    "stderr",
    "stdout",
    "store",
    "sum",
    "take",
    "to_owned",
    "to_path_buf",
    "to_string",
    "to_vec",
    "trim",
    "truncate",
    "try_into",
    "unwrap",
    "unwrap_or",
    "unwrap_or_default",
    "unwrap_or_else",
    "values",
    "wait",
    "with_context",
    "write",
    "write_all",
    "zip",
];

/// Methods that keep the closure they are handed, to run once the caller has returned: a
/// recursion through one is deferred, not deeper.
const DEFERS: &[&str] = &[
    "spawn",
    "spawn_in",
    "defer",
    "defer_in",
    "listener",
    "observe",
    "observe_in",
    "observe_global",
    "subscribe",
    "subscribe_in",
    "push",
    "push_back",
];

/// Methods whose closures take the receiver's elements: `.map(|x| …)` (the second parameter
/// for a fold).
const ELEMENT_CLOSURES: &[&str] = &[
    "map",
    "and_then",
    "filter_map",
    "flat_map",
    "for_each",
    "filter",
    "any",
    "all",
    "find",
    "find_map",
    "position",
    "inspect",
    "map_or",
    "map_or_else",
    "is_some_and",
    "is_ok_and",
    "is_none_or",
    "take_while",
    "skip_while",
    "retain",
    "retain_mut",
    "sort_by_key",
    "sort_by_cached_key",
    "max_by_key",
    "min_by_key",
    "try_for_each",
    "partition",
    "map_while",
    "sort_by",
    "sort_unstable_by",
    "max_by",
    "min_by",
    "dedup_by",
    "group_by",
    "chunk_by",
    "fold",
    "try_fold",
];

/// What a struct or enum holds: every type its fields name, its named fields, its fields by
/// position.
#[derive(Default)]
struct Shape {
    holds: BTreeSet<Vec<String>>,
    named: HashMap<String, Written>,
    positional: HashMap<String, Vec<Written>>,
    generics: BTreeSet<String>,
}

impl Shape {
    fn fields(&mut self, fields: &syn::Fields, variant: &str) {
        for (i, f) in fields.iter().enumerate() {
            type_idents(&f.ty, &mut self.holds);
            match &f.ident {
                Some(id) => {
                    self.named.insert(id.to_string(), written(&f.ty));
                }
                None => {
                    let at = self.positional.entry(variant.to_string()).or_default();
                    at.push(written(&f.ty));
                    if variant.is_empty() {
                        self.named.insert(i.to_string(), written(&f.ty));
                    }
                }
            }
        }
    }
}

/// Strongly connected components with more than one member or an edge to themselves, found
/// without recursion (Tarjan's, with its own stack).
fn cycles(edges: &[BTreeSet<usize>]) -> Vec<Cycle> {
    let n = edges.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut on = vec![false; n];
    let mut stack = Vec::new();
    let mut next = 0;
    let mut out = Vec::new();
    let adj: Vec<Vec<usize>> = edges.iter().map(|e| e.iter().copied().collect()).collect();
    for start in 0..n {
        if index[start] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(start, 0)];
        index[start] = next;
        low[start] = next;
        next += 1;
        stack.push(start);
        on[start] = true;
        while let Some(&mut (v, ref mut k)) = work.last_mut() {
            if *k < adj[v].len() {
                let w = adj[v][*k];
                *k += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on[w] = true;
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(u, _)) = work.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                let mut members = Vec::new();
                loop {
                    let w = stack.pop().unwrap();
                    on[w] = false;
                    members.push(w);
                    if w == v {
                        break;
                    }
                }
                if members.len() > 1 || edges[v].contains(&v) {
                    members.sort();
                    out.push(Cycle { members });
                }
            }
        }
    }
    out
}

/// Finds the calls to `on_smallest_stack` in a test, and reads what the closures handed to them
/// call.
struct Smallest<'a>(&'a mut Probe);

impl<'ast> Visit<'ast> for Smallest<'_> {
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*e.func
            && p.path.segments.last().is_some_and(|s| s.ident == "on_smallest_stack")
        {
            self.0.smallest = true;
            for a in &e.args {
                Inside(self.0).visit_expr(a);
            }
            return;
        }
        syn::visit::visit_expr_call(self, e);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for part in split_commas(m.tokens.clone()) {
            if let Ok(e) = syn::parse2::<syn::Expr>(part) {
                self.visit_expr(&e);
            }
        }
    }

    fn visit_item_fn(&mut self, _: &'ast syn::ItemFn) {}
}

/// What a closure run on the smallest stack calls, and every name it writes.
struct Inside<'a>(&'a mut Probe);

impl<'ast> Visit<'ast> for Inside<'_> {
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*e.func
            && let Some(last) = p.path.segments.last()
        {
            self.0.calls.insert(last.ident.to_string());
        }
        self.passed(&e.args);
        syn::visit::visit_expr_call(self, e);
    }

    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        self.0.calls.insert(e.method.to_string());
        self.passed(&e.args);
        syn::visit::visit_expr_method_call(self, e);
    }

    fn visit_path(&mut self, p: &'ast syn::Path) {
        self.0.names.extend(p.segments.iter().map(|s| s.ident.to_string()));
        syn::visit::visit_path(self, p);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for part in split_commas(m.tokens.clone()) {
            if let Ok(e) = syn::parse2::<syn::Expr>(part) {
                self.visit_expr(&e);
            }
        }
    }
}

impl Inside<'_> {
    /// A function handed on by its name: `.map(super::spans)`.
    fn passed(&mut self, args: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>) {
        for a in args {
            if let syn::Expr::Path(p) = a
                && let Some(last) = p.path.segments.last()
            {
                self.0.calls.insert(last.ident.to_string());
            }
        }
    }
}

struct At<'a> {
    krate: &'a str,
    file: &'a Path,
    lines: &'a [&'a str],
    uses: usize,
}

struct Calls<'a> {
    calls: &'a mut Vec<(Call, bool, Vec<Via>)>,
    /// The closures handed to other functions that the visit is inside.
    via: Vec<Via>,
    /// The closure about to be visited is handed to this function.
    via_next: Option<Via>,
    /// Bare names the function calls, or hands on as an argument, outside a kept closure.
    used_now: BTreeSet<String>,
    nested: &'a mut Vec<syn::ItemFn>,
    /// Names bound in the function: `edit(&mut all)` with a parameter `edit` calls the closure.
    locals: &'a BTreeSet<String>,
    /// The names the function calls as functions: a closure bound to one runs at once.
    called: &'a BTreeSet<String>,
    /// What each name bound so far holds, as far as the code says. Later bindings of a name
    /// replace earlier ones, in the order the code reads.
    env: HashMap<String, Sym>,
    /// How many `async` blocks and kept closures the visit is inside: a call there runs later.
    later: usize,
    /// What the closure about to be visited is handed, as the function it goes to says.
    handed: Option<Vec<Sym>>,
    /// The closure about to be visited is kept to run later: bound by a `let` to a name the
    /// function never calls, handed to `Box::new`, or to a method that keeps it (`DEFERS`, `on_…`).
    kept: bool,
}

/// Every bare name a function calls: `f(x)`.
struct CalledLocals<'a>(&'a mut BTreeSet<String>);

impl<'ast> Visit<'ast> for CalledLocals<'_> {
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*e.func
            && let Some(id) = p.path.get_ident()
        {
            self.0.insert(id.to_string());
        }
        syn::visit::visit_expr_call(self, e);
    }
    fn visit_item_fn(&mut self, _: &'ast syn::ItemFn) {}
}

/// Every name a pattern binds, parameters and closures' included.
struct Locals<'a>(&'a mut BTreeSet<String>);

impl<'ast> Visit<'ast> for Locals<'_> {
    fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
        self.0.insert(p.ident.to_string());
        syn::visit::visit_pat_ident(self, p);
    }
    fn visit_item_fn(&mut self, _: &'ast syn::ItemFn) {}
}

impl<'ast> Visit<'ast> for Calls<'_> {
    fn visit_expr_call(&mut self, e: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*e.func
            && p.qself.is_none()
        {
            let path = segments(&p.path);
            if path.len() == 1 && self.later == 0 {
                self.used_now.insert(path[0].clone());
            }
            if !(path.len() == 1 && self.locals.contains(&path[0])) {
                self.call(Call::Path(path.clone()));
            }
            self.passed(&e.args);
            let keeps = path.ends_with(&["Box".to_string(), "new".to_string()]);
            for (n, a) in e.args.iter().enumerate() {
                self.kept = keeps && matches!(a, syn::Expr::Closure(_));
                if let syn::Expr::Closure(c) = a {
                    let given = (0..c.inputs.len()).map(|i| Sym::FnParam(path.clone(), n, i)).collect();
                    self.handed = Some(given);
                    self.via_next = Some(Via::Path(path.clone(), n));
                }
                self.visit_expr(a);
            }
            return;
        }
        syn::visit::visit_expr_call(self, e);
    }

    /// A function named as a value: `.map(Self::walk)`, `.map(module::walk)`.
    fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
        if p.qself.is_none() && p.path.segments.len() > 1 {
            self.call(Call::Path(segments(&p.path)));
        }
    }

    fn visit_expr_method_call(&mut self, e: &'ast syn::ExprMethodCall) {
        let on = self.sym(&e.receiver);
        let method = e.method.to_string();
        self.call(Call::Method { name: method.clone(), on: on.clone() });
        self.passed(&e.args);
        self.visit_expr(&e.receiver);
        let keeps = DEFERS.contains(&method.as_str()) || method.starts_with("on_");
        for (n, a) in e.args.iter().enumerate() {
            self.kept = keeps && matches!(a, syn::Expr::Closure(_));
            if let syn::Expr::Closure(c) = a
                && (ELEMENT_CLOSURES.contains(&method.as_str()) || HELD.contains(&method.as_str()))
                && c.asyncness.is_none()
            {
                let skip = usize::from(matches!(method.as_str(), "fold" | "try_fold"));
                let two = matches!(
                    method.as_str(),
                    "sort_by" | "sort_unstable_by" | "max_by" | "min_by" | "dedup_by"
                );
                for (i, p) in c.inputs.iter().enumerate() {
                    let sym = if HELD.contains(&method.as_str()) {
                        if i == 0 { Sym::Held(Box::new(on.clone())) } else { Sym::Unknown }
                    } else if i == skip || (two && i < 2) {
                        Sym::Elem(Box::new(on.clone()))
                    } else {
                        Sym::Unknown
                    };
                    self.bind(p, sym);
                }
                self.kept = false;
                self.via_next = None;
                self.visit_expr(&c.body);
                continue;
            }
            if let syn::Expr::Closure(c) = a {
                let given = (0..c.inputs.len())
                    .map(|i| Sym::Param(Box::new(on.clone()), method.clone(), n, i))
                    .collect();
                self.handed = Some(given);
                self.via_next = Some(Via::Method(on.clone(), method.clone(), n));
            }
            self.visit_expr(a);
        }
    }

    fn visit_local(&mut self, l: &'ast syn::Local) {
        if let Some(init) = &l.init {
            let name = match &l.pat {
                syn::Pat::Ident(p) => Some(p.ident.to_string()),
                syn::Pat::Type(t) => match &*t.pat {
                    syn::Pat::Ident(p) => Some(p.ident.to_string()),
                    _ => None,
                },
                _ => None,
            };
            self.kept = matches!(&*init.expr, syn::Expr::Closure(_))
                && name.is_some_and(|n| !self.called.contains(&n));
            self.visit_expr(&init.expr);
            if let Some((_, diverge)) = &init.diverge {
                self.visit_expr(diverge);
            }
            let sym = self.sym(&init.expr);
            self.bind(&l.pat, sym);
        } else {
            self.bind(&l.pat, Sym::Unknown);
        }
    }

    /// `if let` and `while let`.
    fn visit_expr_let(&mut self, e: &'ast syn::ExprLet) {
        self.visit_expr(&e.expr);
        let sym = self.sym(&e.expr);
        self.bind(&e.pat, sym);
    }

    fn visit_expr_match(&mut self, e: &'ast syn::ExprMatch) {
        self.visit_expr(&e.expr);
        let sym = self.sym(&e.expr);
        for arm in &e.arms {
            self.bind(&arm.pat, sym.clone());
            if let Some((_, guard)) = &arm.guard {
                self.visit_expr(guard);
            }
            self.visit_expr(&arm.body);
        }
    }

    fn visit_expr_for_loop(&mut self, e: &'ast syn::ExprForLoop) {
        self.visit_expr(&e.expr);
        let sym = Sym::Elem(Box::new(self.sym(&e.expr)));
        self.bind(&e.pat, sym);
        self.visit_block(&e.body);
    }

    /// A closure's parameters are what it is written to take, or whatever the function it is
    /// handed to gives it, which is not read: untyped. One kept, or `async`, runs later.
    fn visit_expr_closure(&mut self, c: &'ast syn::ExprClosure) {
        let later = std::mem::take(&mut self.kept) || c.asyncness.is_some();
        let mut handed = self.handed.take().unwrap_or_default().into_iter();
        for p in &c.inputs {
            self.bind(p, handed.next().unwrap_or(Sym::Unknown));
        }
        let via = self.via_next.take();
        let handed_on = via.is_some();
        self.via.extend(via);
        self.later += usize::from(later);
        self.visit_expr(&c.body);
        self.later -= usize::from(later);
        if handed_on {
            self.via.pop();
        }
    }

    fn visit_expr_async(&mut self, e: &'ast syn::ExprAsync) {
        self.kept = false;
        self.later += 1;
        self.visit_block(&e.block);
        self.later -= 1;
    }

    /// A macro's arguments, where they read as expressions (`format!`, `vec!`, `write!`, …).
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        for part in split_commas(m.tokens.clone()) {
            if let Ok(e) = syn::parse2::<syn::Expr>(part) {
                self.visit_expr(&e);
            }
        }
    }

    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        if !test_only(&f.attrs) {
            self.nested.push(f.clone());
        }
    }

    fn visit_item_impl(&mut self, _: &'ast syn::ItemImpl) {}
    fn visit_item_mod(&mut self, _: &'ast syn::ItemMod) {}
}

impl Calls<'_> {
    fn call(&mut self, c: Call) {
        self.calls.push((c, self.later > 0, self.via.clone()));
    }

    /// A function handed on by its bare name: `.filter_map(piece_view)`. A name the function
    /// binds itself is a value, not this.
    fn passed(&mut self, args: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>) {
        for a in args {
            if let syn::Expr::Path(p) = a
                && let Some(id) = p.path.get_ident()
                && self.later == 0
            {
                self.used_now.insert(id.to_string());
            }
            if let syn::Expr::Path(p) = a
                && p.qself.is_none()
                && let Some(name) = p.path.get_ident()
                && !self.locals.contains(&name.to_string())
                && name.to_string().starts_with(|c: char| c.is_lowercase())
            {
                self.call(Call::Path(vec![name.to_string()]));
            }
        }
    }

    /// What an expression's type is worked out from.
    fn sym(&mut self, e: &syn::Expr) -> Sym {
        match e {
            syn::Expr::Path(p) if p.qself.is_none() && p.path.is_ident("self") => Sym::Me,
            syn::Expr::Path(p) if p.qself.is_none() && p.path.segments.len() > 1 => {
                // `View::Branches`, `Kind::DEFAULT`: of the type the path names.
                let mut path = segments(&p.path);
                path.pop();
                match path.last() {
                    Some(t) if t.starts_with(char::is_uppercase) && t != "Self" => {
                        Sym::Ty(Written { path, args: vec![] })
                    }
                    Some(t) if t == "Self" => Sym::Me,
                    _ => Sym::Unknown,
                }
            }
            syn::Expr::Path(p) if p.qself.is_none() => p
                .path
                .get_ident()
                .and_then(|id| self.env.get(&id.to_string()).cloned())
                .unwrap_or(Sym::Unknown),
            syn::Expr::Field(f) => {
                let name = match &f.member {
                    syn::Member::Named(id) => id.to_string(),
                    syn::Member::Unnamed(i) => i.index.to_string(),
                };
                Sym::Field(Box::new(self.sym(&f.base)), name)
            }
            syn::Expr::MethodCall(m) => {
                let on = self.sym(&m.receiver);
                let method = m.method.to_string();
                // `.map(|x| x.kid())`: what the closure gives, worked out with `x` an element.
                let closure = m.args.iter().find_map(|a| match a {
                    syn::Expr::Closure(c) => Some(c),
                    _ => None,
                });
                match closure {
                    Some(c) if MAPPED.contains(&method.as_str()) => {
                        let saved = self.env.clone();
                        for p in &c.inputs {
                            self.bind(p, Sym::Elem(Box::new(on.clone())));
                        }
                        let body = self.sym(&c.body);
                        self.env = saved;
                        Sym::Mapped(Box::new(on), Box::new(body), method)
                    }
                    _ => Sym::Ret(Box::new(on), method),
                }
            }
            syn::Expr::Tuple(t) => Sym::Tuple(t.elems.iter().map(|e| self.sym(e)).collect()),
            // Every arm gives the same type: the first that gives one says it.
            syn::Expr::Match(m) => m
                .arms
                .iter()
                .map(|a| self.sym(&a.body))
                .find(|s| !matches!(s, Sym::Unknown))
                .unwrap_or(Sym::Unknown),
            syn::Expr::If(i) => self.block_sym(&i.then_branch),
            syn::Expr::Block(b) => self.block_sym(&b.block),
            syn::Expr::Unsafe(b) => self.block_sym(&b.block),
            syn::Expr::Reference(r) => self.sym(&r.expr),
            syn::Expr::Paren(p) => self.sym(&p.expr),
            syn::Expr::Group(g) => self.sym(&g.expr),
            syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Deref(_)) => self.sym(&u.expr),
            syn::Expr::Try(t) => Sym::Elem(Box::new(self.sym(&t.expr))),
            syn::Expr::Index(i) => Sym::At(Box::new(self.sym(&i.expr))),
            syn::Expr::Cast(c) => Sym::Ty(written(&c.ty)),
            syn::Expr::Struct(s) if s.qself.is_none() => {
                Sym::Ty(Written { path: segments(&s.path), args: vec![] })
            }
            syn::Expr::Call(c) => match &*c.func {
                syn::Expr::Path(p) if p.qself.is_none() && p.path.segments.len() > 1 => {
                    let mut path = segments(&p.path);
                    let f = path.pop().unwrap();
                    let ty = path.last().unwrap();
                    if ty.chars().next().is_some_and(char::is_uppercase) && f.starts_with(char::is_uppercase)
                    {
                        // `Subject::Branch(…)`: a variant of the type.
                        Sym::Ty(Written { path, args: vec![] })
                    } else if ty.chars().next().is_some_and(char::is_uppercase) {
                        Sym::Assoc(Written { path, args: vec![] }, f)
                    } else {
                        path.push(f);
                        Sym::Call(path)
                    }
                }
                syn::Expr::Path(p) if p.qself.is_none() => {
                    let path = segments(&p.path);
                    match path[0].as_str() {
                        "Some" | "Ok" | "Err" => Sym::Unknown,
                        _ if self.locals.contains(&path[0]) => Sym::Unknown,
                        t if t.starts_with(char::is_uppercase) => Sym::Ty(Written { path, args: vec![] }),
                        _ => Sym::Call(path),
                    }
                }
                _ => Sym::Unknown,
            },
            _ => Sym::Unknown,
        }
    }

    /// What a block gives: its last expression, which `let`s inside it do not reach.
    fn block_sym(&mut self, b: &syn::Block) -> Sym {
        match b.stmts.last() {
            Some(syn::Stmt::Expr(e, None)) => self.sym(e),
            _ => Sym::Unknown,
        }
    }

    /// Bind the names `pat` takes out of a value worked out from `sym`.
    fn bind(&mut self, pat: &syn::Pat, sym: Sym) {
        match pat {
            syn::Pat::Ident(p) => {
                if let Some((_, sub)) = &p.subpat {
                    self.bind(sub, sym.clone());
                }
                self.env.insert(p.ident.to_string(), sym);
            }
            syn::Pat::Type(t) => self.bind(&t.pat, Sym::Ty(written(&t.ty))),
            syn::Pat::Reference(r) => self.bind(&r.pat, sym),
            syn::Pat::Paren(p) => self.bind(&p.pat, sym),
            syn::Pat::Or(o) => {
                for c in &o.cases {
                    self.bind(c, sym.clone());
                }
            }
            syn::Pat::Tuple(t) => {
                for (i, e) in t.elems.iter().enumerate() {
                    self.bind(e, Sym::Part(Box::new(sym.clone()), i));
                }
            }
            syn::Pat::TupleStruct(t) => {
                let variant = t.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
                for (i, e) in t.elems.iter().enumerate() {
                    let inner = match variant.as_str() {
                        "Some" | "Ok" => Sym::Elem(Box::new(sym.clone())),
                        "Err" | "None" => Sym::Unknown,
                        _ if t.path.segments.len() == 1 => {
                            Sym::Variant(Box::new(sym.clone()), String::new(), i)
                        }
                        _ => Sym::Variant(Box::new(sym.clone()), variant.clone(), i),
                    };
                    self.bind(e, inner);
                }
            }
            syn::Pat::Struct(s) => {
                for field in &s.fields {
                    if let syn::Member::Named(n) = &field.member {
                        self.bind(&field.pat, Sym::Field(Box::new(sym.clone()), n.to_string()));
                    }
                }
            }
            _ => {}
        }
    }
}

fn split_commas(tokens: TokenStream) -> Vec<TokenStream> {
    let mut out = vec![TokenStream::new()];
    for t in tokens {
        if let TokenTree::Punct(p) = &t
            && (p.as_char() == ',' || p.as_char() == ';')
        {
            out.push(TokenStream::new());
            continue;
        }
        out.last_mut().unwrap().extend([t]);
    }
    out
}

fn segments(p: &syn::Path) -> Vec<String> {
    p.segments.iter().map(|s| s.ident.to_string()).collect()
}

/// A field's type with what a call sees through taken off, `Option` and `Mutex` too.
fn written_open(w: &Written) -> Written {
    match w.name() {
        "Option" | "Mutex" | "RwLock" | "RefCell" if w.args.len() == 1 => written_open(&w.args[0]),
        _ => w.clone(),
    }
}

/// A generics list's parameters bound by `Fn(A, B)`, `FnMut` or `FnOnce`, with what they take.
fn fn_bounds(g: &syn::Generics) -> HashMap<String, Vec<Written>> {
    let mut out = HashMap::new();
    for t in g.type_params() {
        if let Some(args) = fn_bound(&t.bounds) {
            out.insert(t.ident.to_string(), args);
        }
    }
    for p in g.where_clause.iter().flat_map(|w| &w.predicates) {
        if let syn::WherePredicate::Type(t) = p
            && let syn::Type::Path(ty) = &t.bounded_ty
            && let Some(id) = ty.path.get_ident()
            && let Some(args) = fn_bound(&t.bounds)
        {
            out.insert(id.to_string(), args);
        }
    }
    out
}

fn fn_bound(
    bounds: &syn::punctuated::Punctuated<syn::TypeParamBound, syn::Token![+]>,
) -> Option<Vec<Written>> {
    bounds.iter().find_map(|b| {
        let syn::TypeParamBound::Trait(t) = b else { return None };
        let last = t.path.segments.last()?;
        let syn::PathArguments::Parenthesized(args) = &last.arguments else { return None };
        matches!(last.ident.to_string().as_str(), "Fn" | "FnMut" | "FnOnce")
            .then(|| args.inputs.iter().map(written).collect())
    })
}

/// What a closure handed to a parameter of type `t` is given.
fn closure_args(t: &syn::Type, bounds: &HashMap<String, Vec<Written>>) -> Option<Vec<Written>> {
    match t {
        syn::Type::Reference(r) => closure_args(&r.elem, bounds),
        syn::Type::Paren(p) => closure_args(&p.elem, bounds),
        syn::Type::ImplTrait(i) => fn_bound(&i.bounds),
        syn::Type::TraitObject(o) => fn_bound(&o.bounds),
        syn::Type::Path(p) if p.qself.is_none() => {
            if let Some(id) = p.path.get_ident() {
                return bounds.get(&id.to_string()).cloned();
            }
            let last = p.path.segments.last()?;
            let syn::PathArguments::AngleBracketed(a) = &last.arguments else { return None };
            match a.args.first()? {
                syn::GenericArgument::Type(inner)
                    if matches!(last.ident.to_string().as_str(), "Box" | "Rc" | "Arc") =>
                {
                    closure_args(inner, bounds)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The names of a generics list's type parameters.
fn type_params(g: &syn::Generics) -> BTreeSet<String> {
    g.type_params().map(|t| t.ident.to_string()).collect()
}

fn type_name(t: &syn::Type) -> Option<String> {
    match t {
        syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        syn::Type::Reference(r) => type_name(&r.elem),
        _ => None,
    }
}

/// A type as written (`Written`).
fn written(t: &syn::Type) -> Written {
    match t {
        syn::Type::Reference(r) => written(&r.elem),
        syn::Type::Paren(p) => written(&p.elem),
        syn::Type::Group(g) => written(&g.elem),
        syn::Type::Slice(s) => Written::named(&["[]"], vec![written(&s.elem)]),
        syn::Type::Array(a) => Written::named(&["[]"], vec![written(&a.elem)]),
        syn::Type::Tuple(t) => Written::named(&["()"], t.elems.iter().map(written).collect()),
        syn::Type::Path(p) if p.qself.is_none() => {
            let path = segments(&p.path);
            let args: Vec<Written> = match p.path.segments.last().map(|s| &s.arguments) {
                Some(syn::PathArguments::AngleBracketed(a)) => a
                    .args
                    .iter()
                    .filter_map(|g| match g {
                        syn::GenericArgument::Type(t) => Some(written(t)),
                        _ => None,
                    })
                    .collect(),
                _ => vec![],
            };
            let through = [
                "Box",
                "Rc",
                "Arc",
                "Cow",
                "Ref",
                "RefMut",
                "MutexGuard",
                "RwLockReadGuard",
                "RwLockWriteGuard",
            ];
            if path.last().is_some_and(|l| through.contains(&l.as_str())) && args.len() == 1 {
                return args.into_iter().next().unwrap();
            }
            Written { path, args }
        }
        syn::Type::TraitObject(t) => dyn_of(&t.bounds),
        syn::Type::ImplTrait(t) => dyn_of(&t.bounds),
        _ => Written::named(&["?"], vec![]),
    }
}

/// `dyn A + Send`: the first trait that is not a marker, as `Written::dyn_trait` reads it.
fn dyn_of(bounds: &syn::punctuated::Punctuated<syn::TypeParamBound, syn::Token![+]>) -> Written {
    let markers = ["Send", "Sync", "Unpin", "Sized", "Copy", "Clone", "Debug"];
    bounds
        .iter()
        .find_map(|b| match b {
            syn::TypeParamBound::Trait(t) => {
                let name = t.path.segments.last()?.ident.to_string();
                (!markers.contains(&name.as_str())).then(|| Written::named(&["dyn", &name], vec![]))
            }
            _ => None,
        })
        .unwrap_or_else(unknown)
}

/// Every type path a field's type mentions: `Vec<Box<a::Node>>` → Vec, Box, a::Node; borrowed
/// ones too (a `Debug` or `PartialEq` follows a reference as it follows a box). `fn` types are
/// not held.
fn type_idents(t: &syn::Type, out: &mut BTreeSet<Vec<String>>) {
    struct Idents<'a>(&'a mut BTreeSet<Vec<String>>);
    impl<'ast> Visit<'ast> for Idents<'_> {
        fn visit_path(&mut self, p: &'ast syn::Path) {
            self.0.insert(segments(p));
            syn::visit::visit_path(self, p);
        }
        fn visit_type_bare_fn(&mut self, _: &'ast syn::TypeBareFn) {}
    }
    Idents(out).visit_type(t);
}

fn test_only(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|a| {
        let s = quote_tokens(a);
        (s.contains("cfg") && s.contains("test") && !s.contains("not")) || s.starts_with("# [test]")
    })
}

fn quote_tokens<T: quote::ToTokens>(t: &T) -> String {
    t.to_token_stream().to_string()
}

fn parse(file: &Path, text: &str) -> Result<syn::File, String> {
    syn::parse_file(text).map_err(|e| {
        let at = e.span().start();
        format!(
            "{}:{}:{}: does not parse ({e}), so nothing in it is checked",
            file.display(),
            at.line,
            at.column + 1
        )
    })
}

fn use_paths(tree: &syn::UseTree, prefix: Vec<String>, out: &mut Vec<(String, Vec<String>)>) {
    match tree {
        syn::UseTree::Path(p) => {
            let mut next = prefix;
            next.push(p.ident.to_string());
            use_paths(&p.tree, next, out);
        }
        syn::UseTree::Name(n) => {
            let name = n.ident.to_string();
            let mut path = prefix;
            if name == "self" {
                if let Some(last) = path.last().cloned() {
                    out.push((last, path));
                }
                return;
            }
            path.push(name.clone());
            out.push((name, path));
        }
        syn::UseTree::Rename(r) => {
            let mut path = prefix;
            path.push(r.ident.to_string());
            out.push((r.rename.to_string(), path));
        }
        syn::UseTree::Group(g) => {
            for t in &g.items {
                use_paths(t, prefix.clone(), out);
            }
        }
        syn::UseTree::Glob(_) => out.push(("*".into(), prefix)),
    }
}

/// `crate::a::b`, `super::b`, `self::b` from `module`, as a path from the crate's root.
fn absolute(module: &[String], path: &[String]) -> Vec<String> {
    let mut out = module.to_vec();
    let mut rest = path;
    match rest.first().map(String::as_str) {
        Some("crate") => {
            out.clear();
            rest = &rest[1..];
        }
        Some("self") => rest = &rest[1..],
        Some("super") => {
            while rest.first().map(String::as_str) == Some("super") {
                out.pop();
                rest = &rest[1..];
            }
        }
        _ => out.clear(),
    }
    out.extend(rest.iter().cloned());
    out
}

/// `// recursion:` in the comment and attribute lines right above line `line` (1-based).
fn mark_above(lines: &[&str], line: usize) -> Option<String> {
    let mut i = line.saturating_sub(1);
    // The `fn` line itself may follow `pub`, `async` and the like on the same line.
    while i > 0 {
        i -= 1;
        let l = lines[i].trim_start();
        if let Some(at) = l.find(MARK) {
            let mut mark = l[at + MARK.len()..].trim().to_string();
            // A mark runs on over the comment lines below it.
            for next in &lines[i + 1..line.saturating_sub(1)] {
                let n = next.trim_start();
                match n.strip_prefix("//") {
                    Some(more) if !n.starts_with("///") => {
                        mark.push(' ');
                        mark.push_str(more.trim());
                    }
                    _ => break,
                }
            }
            return Some(mark);
        }
        if !(l.starts_with("//")
            || l.starts_with("#[")
            || l.starts_with("#!")
            || l.ends_with(")]")
            || l.ends_with(','))
        {
            return None;
        }
    }
    None
}

/// The workspace's members, by package name and folder, as `cargo metadata` lists them.
fn members(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let out = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["metadata", "--no-deps", "--format-version", "1", "--offline"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let meta: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let mut found: Vec<(String, PathBuf)> = meta["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let dir = Path::new(p["manifest_path"].as_str()?).parent()?.to_path_buf();
            Some((p["name"].as_str()?.to_string(), dir))
        })
        .collect();
    if found.is_empty() {
        return Err("cargo metadata lists no packages".into());
    }
    found.sort();
    Ok(found)
}

fn module_of(rel: &Path) -> Vec<String> {
    let mut parts: Vec<String> = rel.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    let last = parts.pop().unwrap_or_default();
    let stem = last.trim_end_matches(".rs");
    if parts.first().map(String::as_str) == Some("bin") {
        // A binary is a crate of its own: its root is its file.
        return vec![format!("bin:{stem}")];
    }
    if !matches!(stem, "lib" | "main" | "mod") {
        parts.push(stem.to_string());
    }
    parts
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.filter_map(Result::ok) {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests;
