//! Whether a link may lead to a public page about a library, where its ecosystem has no lock file that says where a
//! library is from: Maven, Gradle, SwiftPM and NuGet. A link sends nothing until a person presses it, and says whom it
//! tells the name, so it is there unless the project's own files show that the library may be private.

use regex::Regex;
use serde::Deserialize;

use super::lock::squeezed;
use super::plain::{self, Text};
use super::registry::{NOBODY_S, Registry, is_own};
use super::spec::Spec;
use super::{Ctx, library, locate};
use crate::intel::lang;

/// Which libraries are none of a public registry's, though no registry is named for them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beside {
    /// Files of the checkout by name, or `*.ending`.
    pub file: Vec<String>,
    /// `package` is the library's name. With `of` it is one only where that is one too, as a package has products of other
    /// names. With `address` it is one where that is under an owner of the project's.
    pub pattern: String,
}

/// What is known of a library that a link would name.
pub struct Library<'a> {
    pub package: &'a str,
    pub group: Option<&'a str>,
    /// The path that imports it: `com.google.gson`.
    pub module: &'a [String],
    /// The file that does.
    pub text: &'a str,
}

/// The owner in a path of words: `acme` in `com.acme.orders`, `uk.co.acme.orders` and `Acme.Orders`.
fn owner(path: &str) -> Option<&str> {
    let is_a_domain_s = |word: &str| {
        let is_a_country = word.len() <= 2 && word.chars().all(|c| c.is_ascii_lowercase());
        is_a_country
            || NOBODY_S.contains(&word.to_lowercase().as_str())
            || ["app", "biz", "info"].contains(&word)
    };
    path.split('.').find(|word| !is_a_domain_s(word))
}

/// The first word of `AcmeKit` and of `ACMEKit`: a module is often called after its owner so.
fn first_word(name: &str) -> &str {
    let all: Vec<(usize, char)> = name.char_indices().collect();
    let begins = |three: &&[(usize, char)]| {
        let [(_, before), (_, this), (_, after)] = three else { return false };
        this.is_uppercase() && (before.is_lowercase() || after.is_lowercase())
    };
    all.windows(3).find(begins).map_or(name, |three| &name[..three[1].0])
}

/// Whether a link may name it.
pub fn may_name(ctx: &Ctx, spec: &Spec, registry: &Registry, of: &Library) -> bool {
    let module = of.module.join(".");
    let names = [Some(module.as_str()), of.group, Some(of.package)];
    let names: Vec<&str> = names.into_iter().flatten().filter(|name| !name.is_empty()).collect();
    if names.iter().any(|name| registry.is_known(name)) {
        return true;
    }
    let mut owners = library::owners(ctx, spec);
    let whose = registry.whose.as_deref().and_then(|whose| Regex::new(whose).ok());
    let mine = whose.and_then(|whose| whose.captures(of.text)?.name("name").map(|name| name.as_str()));
    owners.extend(mine.and_then(owner).map(str::to_string));
    !names.is_empty()
        && registry.names_no_other(ctx, names[0])
        && !names
            .iter()
            .filter_map(|name| owner(name))
            .any(|owner| is_own(owner, &owners) || is_own(first_word(owner), &owners))
        && !is_a_folder_here(ctx, of.module)
        && beside(ctx, registry, &owners).is_some_and(|all| {
            let is_it = |near: &str, name: &str| {
                let under = |rest: &str| rest.is_empty() || rest.starts_with('.');
                squeezed(name) == squeezed(near)
                    || locate::fold(name).strip_prefix(&locate::fold(near)).is_some_and(under)
            };
            !all.iter().any(|near| names.iter().any(|name| is_it(near, name)))
        })
}

/// Whether the project has a folder for the module: `com/acme/orders`, where what is asked for is made by the build.
fn is_a_folder_here(ctx: &Ctx, module: &[String]) -> bool {
    let path = module.join("/");
    module.len() > 1
        && lang::repo_files(&ctx.root).iter().any(|file| {
            let folder = crate::intel::shortcuts::folder_of(file);
            folder.strip_suffix(path.as_str()).is_some_and(|rest| rest.is_empty() || rest.ends_with('/'))
        })
}

/// The libraries that the project's build files take from a folder, or from an owner of its own. None where one of the
/// files could not be read.
fn beside(ctx: &Ctx, registry: &Registry, owners: &[String]) -> Option<Vec<String>> {
    let files = lang::repo_files(&ctx.root);
    let is_one = |rule: &Beside, file: &str| {
        let name = file.rsplit('/').next().unwrap_or(file);
        rule.file.iter().any(|wanted| match wanted.strip_prefix('*') {
            Some(ending) => name.ends_with(ending),
            None => name == wanted,
        })
    };
    let (mut all, mut parts): (Vec<String>, Vec<(String, String)>) = Default::default();
    for rule in &registry.beside {
        let Ok(re) = Regex::new(&rule.pattern) else { continue };
        for file in files.iter().filter(|file| is_one(rule, file)) {
            let text = match plain::read(&ctx.root, &ctx.root.join(file), plain::MOST_OF_A_SETTING) {
                Text::Is(text) => text,
                Text::Unread => return None,
                Text::Nowhere => continue,
            };
            for m in re.captures_iter(&text) {
                let get = |name: &str| m.name(name).map(|found| found.as_str());
                let Some(package) = get("package") else { continue };
                match (get("of"), get("address")) {
                    (Some(of), _) => parts.push((package.into(), of.into())),
                    (None, Some(address)) if !is_own(address, owners) => {}
                    (None, _) => all.push(package.into()),
                }
            }
        }
    }
    let of_one = parts.into_iter().filter(|(_, of)| all.iter().any(|one| squeezed(one) == squeezed(of)));
    let products: Vec<String> = of_one.map(|(package, _)| package).collect();
    all.extend(products);
    Some(all)
}
