use super::*;

fn scan(files: &[(&str, &str)]) -> Scan {
    let mut s = Scan::default();
    for (path, text) in files {
        let module = module_of(Path::new(path));
        s.add_file("k", Path::new(path), &module, text).unwrap();
    }
    s
}

fn named(s: &Scan, cycles: &[Cycle]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> =
        cycles.iter().map(|c| c.members.iter().map(|&i| s.funcs[i].label()).collect()).collect();
    out.sort();
    out
}

/// Reach's mount walk as it was on main on 2026-12-16, the calls exactly as written there.
#[test]
fn finds_the_mount_cycle_as_it_shipped() {
    let s = scan(&[(
        "intel/entrypoints.rs",
        r#"
        impl<'a> Files<'a> {
            fn get(&mut self, path: &str) -> Option<&File<'a>> {
                if !self.read.contains_key(path) {
                    let file = self.read_file(path);
                    self.read.insert(path.to_string(), file);
                    if self.mounting { self.mount_file(path); }
                }
                self.read.get(path).and_then(Option::as_ref)
            }
            fn mount_file(&mut self, path: &str) {
                for (name, start, end) in classes {
                    if let Some(first) = self.mounts_of(&name, 0).into_iter().next() {}
                }
            }
            fn mounts_of(&mut self, class: &str, depth: usize) -> Vec<String> {
                if depth >= MAX_MOUNTS { return Vec::new(); }
                for path in paths {
                    let Some(file) = self.get(&path) else { continue };
                }
                out
            }
            fn read_file(&mut self, path: &str) -> Option<File<'a>> { None }
        }
        "#,
    )]);
    assert_eq!(named(&s, &s.call_cycles()), [["Files::get", "Files::mount_file", "Files::mounts_of"]]);
}

#[test]
fn finds_self_calls_through_paths_closures_and_macros() {
    let s = scan(&[
        ("a.rs", "fn walk(n: &N) { n.kids.iter().for_each(|k| walk(k)); }"),
        ("b.rs", "struct T; impl T { fn f(&self) -> String { format!(\"{}\", Self::f(self)) } }"),
        (
            "c.rs",
            "fn g(xs: &[X]) -> Vec<Y> { xs.iter().map(crate::c::g2).collect() } fn g2(x: &X) -> Y { g(&x.more) }",
        ),
        (
            "g.rs",
            "fn view(p: &P) -> Option<V> { Some(V(p.kids.iter().filter_map(view).collect())) } fn not(view: u8) { other(view) }",
        ),
        ("d.rs", "use super::e::back; pub fn there() { back() }"),
        ("e.rs", "pub fn back() { crate::d::there() }"),
        ("f.rs", "use super::*; fn here() { there() }"),
        ("lib.rs", "fn there() { f::here() }"),
    ]);
    assert_eq!(
        named(&s, &s.call_cycles()),
        [
            vec!["T::f"],
            vec!["a::walk"],
            vec!["c::g", "c::g2"],
            vec!["d::there", "e::back"],
            vec!["f::here", "there"],
            vec!["g::view"],
        ]
    );
}

/// What round one of the review found passing, each a recursion with a receiver other than
/// `self` whose type the code writes down.
#[test]
fn finds_calls_on_receivers_whose_type_is_written() {
    let s = scan(&[
        // A free function handed the walker, which calls back into it.
        (
            "a.rs",
            "struct Files; impl Files { fn get(&mut self, p: &str) { mount(self, p) } }
             fn mount(files: &mut Files, p: &str) { files.get(p); }",
        ),
        // Two types, each calling the other's method on what it is handed.
        ("b.rs", "struct A; struct B; impl A { fn a(&self, b: &B) { b.b(self) } } impl B { fn b(&self, a: &A) { a.a(self) } }"),
        // A trait method recursing over a value of another crate's type.
        (
            "c.rs",
            "trait Walk { fn walk(&self) -> usize; }
             impl Walk for serde_json::Value {
                 fn walk(&self) -> usize { match self { Value::Array(all) => all.iter().map(|v| v.walk()).sum(), _ => 1 } }
             }",
        ),
        // `self` under another name.
        ("d.rs", "struct Me; impl Me { fn go(&self, n: u8) { let me = self; if n > 0 { me.go(n - 1) } } }"),
        // A scope that looks a name up in the one around it, through a borrowed field.
        (
            "e.rs",
            "struct Scope<'a> { up: Option<&'a Scope<'a>>, names: Vec<String> }
             impl Scope<'_> {
                 fn find(&self, n: &str) -> bool { self.names.contains(&n.to_string()) || self.up.is_some_and(|u| u.find(n)) }
                 fn find_again(&self, n: &str) -> bool { match self.up { Some(up) => up.find_again(n), None => false } }
                 fn find_more(&self, n: &str) -> bool { if let Some(up) = &self.up { return up.find_more(n) } false }
             }",
        ),
        // A child got from a field, a `for`, a typed `let`, a variant and what a method returns.
        (
            "f.rs",
            "struct Node { kids: Vec<Node>, next: Option<Box<Node>> }
             enum Md { List(Vec<Md>), Text(String) }
             impl Node {
                 fn count(&self) -> usize { let mut n = 1; for k in &self.kids { n += k.count(); } n }
                 fn last(&self) -> usize { let next: &Node = self.next.as_deref().unwrap(); next.last() }
                 fn first(&self) -> Option<&Node> { self.kids.first() }
                 fn down(&self) -> usize { self.first().map_or(0, |k| k.down()) }
             }
             impl Md { fn size(&self) -> usize { match self { Md::List(all) => all.iter().map(|m| m.size()).sum(), Md::Text(_) => 1 } } }",
        ),
        // What round two found passing: an element got from a container, through its `Option`.
        (
            "h.rs",
            "struct T { nodes: Vec<N>, by: HashMap<String, N> }
             struct N;
             impl N {
                 fn a1(&self, t: &T) { if let Some(n) = t.nodes.get(0) { n.a1(t) } }
                 fn a2(&self, t: &T) { t.nodes.first().map(|n| n.a2(t)); }
                 fn a3(&self, t: &T, k: String) { t.by.get(&k).unwrap().a3(t, k) }
                 fn a6(&self, t: &T) -> usize { t.nodes.iter().find(|n| n.ok()).map_or(0, |n| n.a6(t)) }
                 fn ok(&self) -> bool { true }
             }",
        ),
    ]);
    assert_eq!(
        named(&s, &s.call_cycles()),
        [
            vec!["A::a", "B::b"],
            vec!["Files::get", "a::mount"],
            vec!["Md::size"],
            vec!["Me::go"],
            vec!["N::a1"],
            vec!["N::a2"],
            vec!["N::a3"],
            vec!["N::a6"],
            vec!["Node::count"],
            vec!["Node::down"],
            vec!["Node::last"],
            vec!["Scope::find"],
            vec!["Scope::find_again"],
            vec!["Scope::find_more"],
            vec!["Value::walk"],
        ]
    );
}

#[test]
fn leaves_calls_that_only_share_a_name() {
    let s = scan(&[
        ("a.rs", "fn len(xs: &[u8]) -> usize { xs.len() } fn get(m: &M) -> u8 { m.map.get(0) }"),
        (
            "b.rs",
            "struct S; impl S { fn get(&self) -> u8 { self.inner.get() } fn new() -> S { Other::new() } }",
        ),
        (
            "c.rs",
            "fn new() -> X { X::new() } #[cfg(test)] mod tests { fn t() { t() } } #[cfg(test)] mod more;",
        ),
        ("c/more.rs", "fn t() { t() }"),
        // A wrapper calling what it wraps by the same name, held as a trait object.
        (
            "d.rs",
            "trait Forge { fn get_pr(&self) -> Pr; }
             struct Cached { inner: Box<dyn Forge> }
             impl Forge for Cached { fn get_pr(&self) -> Pr { self.inner.get_pr() } }",
        ),
        // A parameter or closure named like the function.
        (
            "e.rs",
            "fn edit(edit: impl FnOnce()) { edit() } fn stop() { let rail = |x| x; rail(1); } fn rail() { stop() }",
        ),
        // A trait's method that hands over to the inherent one of the same name.
        (
            "f.rs",
            "struct Review; impl Review { fn parse(t: &str) {} } impl Document for Review { fn parse(t: &str) { Review::parse(t) } fn empty(&self) { Review::empty(self) } } impl Review { fn empty(&self) {} }",
        ),
        // A method of the same name on a field of another type.
        (
            "g.rs",
            "struct Tab { view: View } struct View; impl View { fn draw(&self) {} } impl Tab { fn draw(&self) { self.view.draw() } }",
        ),
    ]);
    assert!(s.call_cycles().is_empty(), "{:?}", named(&s, &s.call_cycles()));
}

#[test]
fn finds_types_that_hold_themselves() {
    let s = scan(&[
        (
            "a.rs",
            "struct Tree { kids: Vec<Tree> } enum Md { Text(String), List(Vec<Item>) } struct Item { body: Md } struct Scope<'a> { up: Option<&'a Scope<'a>> } struct State { s: b::State }",
        ),
        ("b.rs", "pub struct State { x: u8 } struct Holder { s: State }"),
    ]);
    let mut found: Vec<Vec<&str>> = s
        .type_cycles()
        .iter()
        .map(|c| c.members.iter().map(|&i| s.types[i].name.as_str()).collect())
        .collect();
    found.sort();
    assert_eq!(found, [vec!["Md", "Item"], vec!["Scope"], vec!["Tree"]]);
}

fn verdicts(s: &Scan) -> Vec<Result<String, String>> {
    s.call_cycles().iter().map(|c| s.verdict(c, false)).collect()
}

#[test]
fn a_mark_names_its_bound_its_members_and_a_test_that_drives_one_of_them() {
    let test = "#[test] fn walk_is_deep() { work::on_smallest_stack(|| walk()); }";
    let ok = scan(&[
        ("a.rs", "// recursion: one per directory level; deep test: walk_is_deep\nfn walk() { walk() }"),
        ("t.rs", test),
    ]);
    assert_eq!(verdicts(&ok), [Ok("one per directory level; deep test: walk_is_deep".into())]);

    let missing = scan(&[("a.rs", "// recursion: bounded; deep test: nothing_here\nfn walk() { walk() }")]);
    assert_eq!(verdicts(&missing), [Err("no fn `nothing_here`".into())]);

    // A test on the smallest stack that never calls the recursion proves nothing.
    let idle = scan(&[
        ("a.rs", "// recursion: bounded; deep test: idle\nfn walk() { walk() }"),
        ("t.rs", "#[test] fn idle() { work::on_smallest_stack(|| ()); }"),
    ]);
    assert_eq!(
        verdicts(&idle),
        [Err("`idle` calls none of walk, nor anything that reaches one, inside `on_smallest_stack`".into())]
    );

    // Only a test counts, however it is written.
    let fake = scan(&[
        ("a.rs", "// recursion: bounded; deep test: fake\nfn walk() { walk() }"),
        ("t.rs", "fn fake() { work::on_smallest_stack(|| 1); let walk = 0; }"),
    ]);
    assert_eq!(verdicts(&fake), [Err("`fake` is not a #[test]".into())]);

    // A member called beside the smallest stack, not on it, proves nothing either.
    let beside = scan(&[
        ("a.rs", "// recursion: bounded; deep test: beside\nfn walk() { walk() }"),
        ("t.rs", "#[test] fn beside() { walk(); work::on_smallest_stack(|| 1); }"),
    ]);
    assert!(verdicts(&beside)[0].is_err(), "{:?}", verdicts(&beside));

    // Calling something that reaches a member counts.
    let through = scan(&[
        ("a.rs", "// recursion: bounded; deep test: through\nfn walk() { walk() } pub fn start() { walk() }"),
        ("t.rs", "#[test] fn through() { work::on_smallest_stack(|| start()); }"),
    ]);
    assert!(verdicts(&through)[0].is_ok(), "{:?}", verdicts(&through));
}

#[test]
fn a_mark_holds_only_for_the_members_it_lists() {
    let test = "#[test] fn deep() { work::on_smallest_stack(|| a()); }";
    let two = "fn a() { b() }\nfn b() { a() }";
    let three = "fn a() { b() }\nfn b() { c() }\nfn c() { a() }";
    // One function marked, standing for itself alone, while the cycle is two.
    let alone =
        scan(&[("x.rs", &format!("// recursion: one level; deep test: deep\n{two}")), ("t.rs", test)]);
    assert_eq!(
        verdicts(&alone),
        [Err("the mark on `x::a` names the cycle x::a; it is now x::a, x::b".into())]
    );
    let listed = "// recursion: one level; cycle: x::a, x::b; deep test: deep\n";
    let both = scan(&[("x.rs", &format!("{listed}{two}")), ("t.rs", test)]);
    assert!(verdicts(&both)[0].is_ok(), "{:?}", verdicts(&both));
    // A function that joins later makes the mark wrong.
    let joined = scan(&[("x.rs", &format!("{listed}{three}")), ("t.rs", test)]);
    assert_eq!(
        verdicts(&joined),
        [Err("the mark on `x::a` names the cycle x::a, x::b; it is now x::a, x::b, x::c".into())]
    );
    // And a mark on a function that no longer recurses is left behind.
    let gone = scan(&[("x.rs", "// recursion: one level; deep test: deep\nfn a() {}"), ("t.rs", test)]);
    assert_eq!(gone.stale_marks(&gone.call_cycles(), &gone.type_cycles()), ["x.rs:2 x::a"]);
}

/// A receiver it cannot type calls every method of that name that takes `self`: a false cycle is
/// marked or broken, a missed one ships.
#[test]
fn a_call_it_cannot_type_counts_as_every_method_of_that_name() {
    let s = scan(&[
        // A closure's parameter handed over by another crate's method.
        (
            "a.rs",
            "struct V; impl V { fn visit_node(&self, xs: Foreign) { xs.each(|n| n.visit_node(other())) } }",
        ),
        // A trait object behind a field of a field.
        (
            "b.rs",
            "trait Walk { fn step(&self); }
             struct Holder { w: Box<dyn Walk> } struct Leaf { h: Holder }
             impl Walk for Leaf { fn step(&self) { self.h.w.step() } }",
        ),
        // A generic.
        (
            "c.rs",
            "trait Grow { fn grow(&self); } fn go<T: Grow>(t: &T) { t.grow() }
             struct Bud; impl Grow for Bud { fn grow(&self) { go(self) } }",
        ),
    ]);
    assert_eq!(
        named(&s, &s.call_cycles()),
        [vec!["Leaf::step"], vec!["V::visit_node"], vec!["c::go", "Bud::grow"]]
    );
}

/// Work queued to run later starts on a fresh stack: only calls made at once go round.
#[test]
fn a_call_queued_for_later_is_not_a_cycle() {
    let s = scan(&[(
        "a.rs",
        "struct App;
         fn queue(f: impl FnOnce() + 'static) { let job = Box::new(move || f()); jobs().push(job) }
         fn now(f: impl FnOnce()) { f() }
         impl App {
             fn spawned(&mut self, cx: &mut Context<Self>) { cx.spawn(async move |this, cx| this.update(cx, |this, cx| this.spawned(cx))); }
             fn deferred(&mut self, window: &mut Window, cx: &mut Context<Self>) { cx.defer_in(window, |this, window, cx| this.deferred(window, cx)); }
             fn listened(&mut self, cx: &mut Context<Self>) { div().on_click(cx.listener(|this, _, _, cx| this.listened(cx))); }
             fn boxed(&mut self) { let f: Box<dyn Fn(&mut App)> = Box::new(|this| this.boxed()); keep(f) }
             fn kept(&mut self) { let again = || self.kept(); keep(again) }
             fn queued(&'static mut self) { queue(move || self.queued()) }
             fn called(&mut self) { let again = || self.called(); again() }
             fn direct(&mut self) { now(|| self.direct()) }
         }",
    )]);
    assert_eq!(named(&s, &s.call_cycles()), [["App::called"], ["App::direct"]]);
}

#[test]
fn a_file_that_does_not_parse_is_an_error_naming_it() {
    let mut s = Scan::default();
    let err = s.add_file("k", Path::new("crates/k/src/a.rs"), &[], "fn a( {").unwrap_err();
    assert!(err.starts_with("crates/k/src/a.rs:1:"), "{err}");
    assert!(err.contains("nothing in it is checked"), "{err}");
}
