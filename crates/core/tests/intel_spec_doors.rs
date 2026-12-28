//! A route an OpenAPI document declares: the generator writes `OwnersApi` at build time, so the
//! repository holds the spec and a controller implementing an interface it never declares.

mod support;

use murdock_core::intel::framework;
use support::reach::reached;
use support::{commit, repo};

fn put(work: &std::path::Path, path: &str, text: &str, msg: &str) {
    std::fs::create_dir_all(work.join(path).parent().unwrap()).unwrap();
    commit(work, path, text, msg);
}

#[test]
fn a_spec_s_operation_is_the_door_of_the_method_named_for_it() {
    let (_tmp, work, git) = repo();
    put(&work, "pom.xml", "<project><dependency>spring-boot-starter-web</dependency></project>\n", "pom");
    put(
        &work,
        "src/main/resources/openapi.yml",
        "openapi: 3.0.1\npaths:\n  /owners:\n    get:\n      operationId: listOwners\n  /owners/{id}:\n    get:\n      \
         operationId: getOwner\n",
        "spec",
    );
    put(
        &work,
        "src/main/java/app/Clinic.java",
        "package app;\n\nclass Clinic {\n    int owners() { return 1; }\n}\n",
        "svc",
    );
    put(
        &work,
        "src/main/java/app/OwnerController.java",
        "package app;\n\nclass OwnerController implements OwnersApi {\n    private Clinic clinic;\n\n    \
         @Override\n    public int listOwners() { return clinic.owners(); }\n\n    \
         @Override\n    public int getOwner() { return 0; }\n}\n",
        "controller",
    );
    // A method of that name in a class that implements nothing generated is not the door.
    put(
        &work,
        "src/main/java/app/Report.java",
        "package app;\n\nclass Report {\n    private Clinic clinic;\n    int listOwners() { return clinic.owners(); }\n}\n",
        "report",
    );
    let path = work.join("src/main/java/app/Clinic.java");
    std::fs::write(&path, std::fs::read_to_string(&path).unwrap().replace("return 1", "return 2")).unwrap();
    let packs = framework::load(&work);
    assert!(packs.applied.iter().any(|a| a.framework.manifest.name == "openapi"), "{:?}", packs.refused);
    let walk = reached(&work, &git, &packs);
    let doors: Vec<(&str, &str)> = walk.doors.iter().map(|d| (d.label.as_str(), d.at.as_str())).collect();
    assert_eq!(doors, vec![("GET /owners", "OwnerController.listOwners")], "{:#?}", walk.doors);
}
