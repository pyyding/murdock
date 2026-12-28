//! Reach on a JAX-RS service: a common method name written bare in unrelated classes, a response
//! type whose method bodies name other types, and a walk that a common name would exhaust.

mod support;

use std::path::Path;

use murdock_core::intel::entrypoints::Entrypoints;
use murdock_core::intel::framework;
use support::reach::reached;
use support::tool::write;
use support::{commit, repo, sh};

/// `commit`, with the file's folders made first.
fn put(work: &Path, path: &str, text: &str, msg: &str) {
    std::fs::create_dir_all(work.join(path).parent().unwrap()).unwrap();
    commit(work, path, text, msg);
}

fn labels(e: &Entrypoints) -> Vec<&str> {
    let mut l: Vec<&str> = e.doors.iter().map(|d| d.label.as_str()).collect();
    l.sort();
    l
}

const POM: &str = "<project><dependency>jakarta.ws.rs-api</dependency></project>\n";

#[test]
fn a_bare_call_in_an_unrelated_class_is_not_the_new_method() {
    let (_tmp, work, git) = repo();
    put(&work, "pom.xml", POM, "pom");
    put(&work, "src/api/UserService.java", "package api;\n\npublic class UserService {\n}\n", "svc");
    put(
        &work,
        "src/api/BaseApi.java",
        "package api;\n\npublic class BaseApi {\n    protected String getUserId() { return \"me\"; }\n}\n",
        "base",
    );
    // Its own getUserId.
    write(
        &work,
        "src/api/OwnApi.java",
        "package api;\n\n@Path(\"/own\")\npublic class OwnApi {\n    @GET\n    public String get() {\n        \
         return getUserId();\n    }\n\n    private String getUserId() { return \"x\"; }\n}\n",
    );
    // The base's getUserId.
    write(
        &work,
        "src/api/InheritApi.java",
        "package api;\n\n@Path(\"/inherit\")\npublic class InheritApi extends BaseApi {\n    @GET\n    \
         public String get() {\n        return getUserId();\n    }\n}\n",
    );
    // The new method, through a field typed as its class.
    write(
        &work,
        "src/api/UsersApi.java",
        "package api;\n\n@Path(\"/users\")\npublic class UsersApi {\n    private UserService users;\n\n    \
         @GET\n    public String get() {\n        return users.getUserId();\n    }\n}\n",
    );
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-qm", "apis"]);
    write(
        &work,
        "src/api/UserService.java",
        "package api;\n\npublic class UserService {\n    public String getUserId() {\n        return \"u\";\n    }\n}\n",
    );
    let e = reached(&work, &git, &framework::load(&work));
    assert_eq!(labels(&e), vec!["GET /users"], "{:#?}", e.doors);
}

#[test]
fn a_local_in_a_method_of_the_response_is_not_its_contract() {
    let (_tmp, work, git) = repo();
    put(&work, "pom.xml", POM, "pom");
    put(
        &work,
        "src/api/PricingService.java",
        "package api;\n\npublic class PricingService {\n    public int price() { return 1; }\n}\n",
        "pricing",
    );
    put(&work, "src/api/BaseResponse.java", "package api;\n\npublic class BaseResponse {\n}\n", "base");
    put(
        &work,
        "src/api/OrderResponse.java",
        "package api;\n\npublic class OrderResponse extends BaseResponse {\n    private String id;\n\n    \
         public int total() {\n        PricingService p = Locator.get(PricingService.class);\n        \
         return 0;\n    }\n}\n",
        "response",
    );
    put(
        &work,
        "src/api/OrdersApi.java",
        "package api;\n\n@Path(\"/orders\")\npublic class OrdersApi {\n    \
         private PricingService pricing;\n\n    @GET\n    public OrderResponse get() {\n        \
         pricing.price();\n        return new OrderResponse();\n    }\n}\n",
        "api",
    );
    // The service gains a field (so its type is edited) and the handler reaches it by its own call.
    write(
        &work,
        "src/api/PricingService.java",
        "package api;\n\npublic class PricingService {\n    private int rate;\n\n    \
         public int price() { return 2; }\n}\n",
    );
    write(
        &work,
        "src/api/BaseResponse.java",
        "package api;\n\npublic class BaseResponse {\n    private String trace;\n}\n",
    );
    let e = reached(&work, &git, &framework::load(&work));
    let door = e.doors.iter().find(|d| d.label == "GET /orders").expect("the endpoint is reached");
    let contract: Vec<(&str, Option<&str>, bool)> =
        door.contract.iter().map(|c| (c.ty.as_str(), c.via.as_deref(), c.extends)).collect();
    assert_eq!(contract, vec![("BaseResponse", Some("OrderResponse"), true)]);
}

#[test]
fn a_common_name_does_not_spend_the_walk_the_changed_type_needs() {
    let (_tmp, work, git) = repo();
    put(&work, "pom.xml", POM, "pom");
    put(&work, "src/api/UserService.java", "package api;\n\npublic class UserService {\n}\n", "svc");
    put(
        &work,
        "src/api/OrderResponse.java",
        "package api;\n\npublic class OrderResponse {\n    private String id;\n}\n",
        "response",
    );
    put(
        &work,
        "src/api/OrdersApi.java",
        "package api;\n\n@Path(\"/orders\")\npublic class OrdersApi {\n    @GET\n    \
         public OrderResponse get() {\n        return new OrderResponse();\n    }\n}\n",
        "api",
    );
    // 1200 methods calling getUserId on a receiver nothing types: name-only hops.
    for f in 0..12 {
        let mut text = format!("package other;\n\npublic class Calls{f} {{\n");
        for m in 0..100 {
            text.push_str(&format!(
                "    public String m{m}(Object o) {{\n        return o.getUserId();\n    }}\n"
            ));
        }
        text.push_str("}\n");
        write(&work, &format!("src/other/Calls{f}.java"), &text);
    }
    sh(&work, &["add", "-A"]);
    sh(&work, &["commit", "-qm", "callers"]);
    write(
        &work,
        "src/api/UserService.java",
        "package api;\n\npublic class UserService {\n    public String getUserId() {\n        return \"u\";\n    }\n}\n",
    );
    write(
        &work,
        "src/api/OrderResponse.java",
        "package api;\n\npublic class OrderResponse {\n    private String id;\n    private String kind;\n}\n",
    );
    let e = reached(&work, &git, &framework::load(&work));
    let door = e.doors.iter().find(|d| d.label == "GET /orders");
    assert!(door.is_some_and(|d| d.intended), "{:?} truncated={}", labels(&e), e.truncated);
}
