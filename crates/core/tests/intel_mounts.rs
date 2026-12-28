//! A route written across classes: JAX-RS's root `@Path`, a sub-resource locator handing
//! `/catalog` to another class, and that class's own method — read as one route.

mod support;

use murdock_core::intel::{entrypoints::entrypoints, framework, impact::impact, index::Index};
use support::reach::reached;
use support::{commit, repo, sh};

#[test]
fn a_locator_puts_its_path_in_front_of_the_class_it_returns() {
    let (_tmp, work, git) = repo();
    std::fs::create_dir_all(work.join("svc/src/api")).unwrap();
    commit(&work, "svc/pom.xml", "<project><dependency>jakarta.ws.rs-api</dependency></project>\n", "pom");
    commit(
        &work,
        "svc/src/api/RootApi.java",
        "package api;\n\n@Path(\"/v3\")\npublic class RootApi {\n    @Path(\"/catalog\")\n    \
         public Class<CatalogApi> catalog() { return CatalogApi.class; }\n}\n",
        "root",
    );
    commit(
        &work,
        "svc/src/api/CatalogApi.java",
        "package api;\n\npublic class CatalogApi {\n    @POST\n    @Path(\"/search\")\n    \
         public String search(String b) {\n        return b;\n    }\n\n    @Path(\"/books\")\n    \
         public Class<?> books() { return BookApi.class; }\n}\n",
        "catalog",
    );
    commit(
        &work,
        "svc/src/api/BookApi.java",
        "package api;\n\npublic class BookApi {\n    @DELETE\n    @Path(\"/{id}\")\n    \
         public void remove(String id) {\n        int x = 1;\n    }\n}\n",
        "books",
    );
    let edit = |path: &str, from: &str, to: &str| {
        let text = std::fs::read_to_string(work.join(path)).unwrap();
        std::fs::write(work.join(path), text.replace(from, to)).unwrap();
    };
    edit("svc/src/api/CatalogApi.java", "return b;", "return b.trim();");
    edit("svc/src/api/BookApi.java", "int x = 1;", "int x = 2;");

    let packs = framework::load(&work);
    assert!(packs.applied.iter().any(|a| a.framework.manifest.name == "jax-rs"), "a nested pom is read");
    let walk = reached(&work, &git, &packs);
    let mut labels: Vec<&str> = walk.doors.iter().map(|d| d.label.as_str()).collect();
    labels.sort();
    assert_eq!(labels, vec!["DELETE /v3/catalog/books/{id}", "POST /v3/catalog/search"]);
}

/// Resources mounting resources hundreds deep, read on a thread with the stack macOS gives a
/// background queue: the walk keeps its own stack, so the chain cannot run the thread's out.
#[test]
fn a_chain_of_hundreds_of_mounts_fits_a_small_stack() {
    const CHAIN: usize = 1000;
    let (_tmp, work, git) = repo();
    std::fs::create_dir_all(work.join("svc/src/api")).unwrap();
    std::fs::write(
        work.join("svc/pom.xml"),
        "<project><dependency>jakarta.ws.rs-api</dependency></project>\n",
    )
    .unwrap();
    let resource = |i: usize, last: &str| {
        let root = if i == 0 { "@Path(\"/v\")\n" } else { "" };
        let body = if i == CHAIN {
            format!(
                "    @GET\n    @Path(\"/x\")\n    public String get() {{\n        return \"{last}\";\n    }}\n"
            )
        } else {
            let next = i + 1;
            format!(
                "    @Path(\"/s{next}\")\n    public Class<Res{next}> next() {{ return Res{next}.class; }}\n"
            )
        };
        format!("package api;\n\n{root}public class Res{i} {{\n{body}}}\n")
    };
    for i in 0..=CHAIN {
        std::fs::write(work.join(format!("svc/src/api/Res{i}.java")), resource(i, "a")).unwrap();
    }
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-qm", "chain"]);
    std::fs::write(work.join(format!("svc/src/api/Res{CHAIN}.java")), resource(CHAIN, "b")).unwrap();
    sh(&work, &["add", "-A"]);

    let index = Index::build(&git).unwrap();
    let diff = git.diff_staged().unwrap();
    let found = impact(&git, &diff, None, &index);
    let packs = framework::load(&work);
    let labels = murdock_core::work::on_smallest_stack(|| {
        let walk = entrypoints(&index, &git, None, &diff, &found.touched, &packs);
        walk.doors.iter().map(|d| d.label.clone()).collect::<Vec<_>>()
    });
    let tail: String = (CHAIN - 4..=CHAIN).map(|i| format!("/s{i}")).collect();
    assert_eq!(labels, vec![format!("GET {tail}/x")], "mounts are followed six resources deep");
}
