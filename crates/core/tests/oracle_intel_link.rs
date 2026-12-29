//! Law: a click on a library's name in Java, Kotlin, Swift and C# has a link to a public page, which names that library,
//! exactly where nothing in the project says that the library may be private. What says so: a registry of the project's
//! that is not a public one, a settings file that could not be read, the library being taken from a folder or from an
//! owner of the project's, its name beginning like the project's own, or a folder of the project for it. What the
//! platform's maker publishes always has one, and signs about another library take none away.
//!
//! Source: decided 2026-12-28: the link is back for these four, and a library that is plainly local gets none;
//! `docs/code-intelligence.md`, "A library that is not here".
//! Domain: projects of Gradle, Maven, SwiftPM, Xcode and NuGet with up to three signs, private and harmless ones mixed, a
//! public library, one of the project's own owner and one of the platform's; settings files that are links out of the
//! project. Held apart: languages with a lock file (`oracle_intel_library.rs`).
//! Reference: a table of what each sign says, written beside it.
//! Production path: `deps::resolve_in`, behind the card and `intel peek`.
//! Prove it rejects: `a_link_too_many_is_seen`.

mod oracle;
mod support;

use std::collections::BTreeMap;
use std::path::Path;

use murdock_core::intel::deps::{Ctx, resolve_in};
use proptest::prelude::*;
use proptest::strategy::ValueTree as _;
use support::git_ok;
use support::tool::put;

/// What a sign takes the link from.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Takes {
    Nothing,
    /// From all but what the platform's maker publishes.
    All,
}
use Takes::*;

struct Project {
    from: &'static str,
    /// What the file begins with.
    text: &'static str,
    /// How it imports a library: what stands in it, the name that is clicked, and the page.
    public: [&'static str; 3],
    /// Those of `acme`, who has the project.
    own: &'static [[&'static str; 2]],
    /// One whose maker runs the registry.
    known: [&'static str; 3],
    /// The file, what stands in it, and what that says of the public library. None: the file leads out of the project.
    signs: &'static [(&'static str, Option<&'static str>, Takes)],
}

const JAVA: Project = Project {
    from: "app/src/main/java/com/acme/Feed.java",
    text: "package com.acme;\n",
    public: [
        "import com.missing.Thing;",
        "Thing",
        "https://central.sonatype.com/search?q=fc:com.missing.Thing",
    ],
    own: &[
        ["import com.acme.orders.Order;", "Order"],
        ["import de.acme.orders.Order;", "Order"],
        ["import uk.co.acme.Order;", "Order"],
    ],
    known: [
        "import kotlinx.coroutines.Job;",
        "Job",
        "https://central.sonatype.com/search?q=fc:kotlinx.coroutines.Job",
    ],
    signs: &JVM_SIGNS,
};

const KOTLIN: Project = Project {
    from: "app/src/main/kotlin/com/acme/Feed.kt",
    text: "package com.acme\n",
    public: [
        "import com.missing.Thing",
        "Thing",
        "https://central.sonatype.com/search?q=fc:com.missing.Thing",
    ],
    own: &[["import com.acme.orders.Order", "Order"], ["import app.acme.orders.Order", "Order"]],
    known: [
        "import kotlinx.coroutines.Job",
        "Job",
        "https://central.sonatype.com/search?q=fc:kotlinx.coroutines.Job",
    ],
    signs: &JVM_SIGNS,
};

const JVM_SIGNS: [(&str, Option<&str>, Takes); 18] = [
    ("app/build.gradle", Some("implementation files('libs/partner.jar')"), All),
    (
        "app/build.gradle.kts",
        Some("implementation(fileTree(mapOf(\"dir\" to \"libs\", \"include\" to listOf(\"*.jar\"))))"),
        All,
    ),
    ("build.gradle", Some("inputs.files('README.md')"), Nothing),
    ("pom.xml", Some("<scope>system</scope><systemPath>${basedir}/lib/partner.jar</systemPath>"), All),
    ("build.gradle", Some("repositories { mavenCentral()\n google() }"), Nothing),
    ("app/build.gradle", Some("repositories { maven { url 'https://repo1.maven.org/maven2/' } }"), Nothing),
    ("app/build.gradle", Some("repositories { maven { url 'https://nexus.corp.example/all' } }"), All),
    ("build.gradle.kts", Some("repositories { maven(\"https://nexus.corp.example/all\") }"), All),
    (
        "settings.gradle.kts",
        Some("maven {\n name = \"x\"\n url = uri(\"https://nexus.corp.example/all\")\n}"),
        All,
    ),
    ("settings.gradle", Some("maven { credentials { username 'a' }\n url \"$nexus/all\" }"), All),
    ("gradle/repos.gradle", Some("repositories { mavenLocal() }"), All),
    ("app/build.gradle.kts", Some("repositories { flatDir { dirs(\"libs\") } }"), All),
    ("settings.gradle.kts", None, All),
    (
        "pom.xml",
        Some("<repository><id>a</id><url>https://repo.maven.apache.org/maven2</url></repository>"),
        Nothing,
    ),
    ("pom.xml", Some("<repository><id>a</id><url>https://nexus.corp.example/all</url></repository>"), All),
    (
        ".mvn/settings.xml",
        Some("<mirror><mirrorOf>*</mirrorOf><url>https://nexus.corp.example</url></mirror>"),
        All,
    ),
    ("lib/src/main/java/com/missing/Other.java", Some("package com.missing;"), All),
    ("lib/src/main/java/com/missing2/Other.java", Some("package com.missing2;"), Nothing),
];

const SWIFT: Project = Project {
    from: "Sources/App/Feed.swift",
    text: "",
    public: ["import Lantern", "Lantern", "https://swiftpackageindex.com/search?query=Lantern"],
    own: &[["import AcmeKit", "AcmeKit"], ["import ACMEKit", "ACMEKit"], ["import Acme", "Acme"]],
    known: ["import SwiftUI", "SwiftUI", "https://developer.apple.com/documentation/SwiftUI/SwiftUI"],
    signs: &[
        (
            "Package.swift",
            Some(".package(url: \"https://github.com/lamps/Lantern.git\", from: \"1.0.0\"),"),
            Nothing,
        ),
        (
            "Package.swift",
            Some(".package(url: \"https://git.corp.example/lamps/Lantern.git\", from: \"1.0.0\"),"),
            All,
        ),
        ("Package.swift", Some(".package(url: \"git@github.com:acme/lantern.git\", from: \"1.0.0\"),"), All),
        (
            "Package.swift",
            Some(".package(url: \"https://github.com/acme/other.git\", from: \"1.0.0\"),"),
            Nothing,
        ),
        ("Package.swift", Some(".package(path: \"../Lantern\"),"), All),
        ("Package.swift", Some(".package(name: \"Lantern\", path: \"../l\"),"), All),
        ("Package.swift", Some(".package(path: \"../Other\"),"), Nothing),
        (
            "Package.swift",
            Some(".package(path: \"../lamps\"),\n.product(name: \"Lantern\", package: \"lamps\"),"),
            All,
        ),
        ("Package.swift", Some(".product(name: \"Lantern\", package: \"lights\"),"), Nothing),
        ("Package.swift", None, All),
        ("Modules/More/More.xcodeproj/project.pbxproj", None, All),
        ("App.xcodeproj/project.pbxproj", Some("relativePath = ../Lantern;"), All),
        ("App.xcodeproj/project.pbxproj", Some("relativePath = ../Other;"), Nothing),
        ("App.xcodeproj/project.pbxproj", Some("isa = PBXNativeTarget;\n\tname = Lantern;"), All),
        ("App.xcodeproj/project.pbxproj", Some("repositoryURL = \"https://git.corp.example/a/b\";"), All),
    ],
};

const CSHARP: Project = Project {
    from: "src/App/Feed.cs",
    text: "namespace Acme.App;\n",
    public: ["using Lantern.Json;", "Reader", "https://www.nuget.org/packages?q=Lantern.Json"],
    own: &[["using Acme.Orders;", "Order"], ["using AcmeOrders.Data;", "Order"]],
    known: [
        "using System.Text.Json;",
        "JsonDocument",
        "https://learn.microsoft.com/dotnet/api/System.Text.Json.JsonDocument",
    ],
    signs: &[
        (
            "Directory.Build.props",
            Some(
                "<RestoreSources Condition=\"'$(CI)' == ''\">https://nuget.corp.example/v3/index.json</RestoreSources>",
            ),
            All,
        ),
        (
            "src/App/App.csproj",
            Some("<ProjectReference Condition=\"a\" Include=\"..\\Lantern.csproj\" />"),
            All,
        ),
        ("lib/Other.csproj", None, All),
        ("nuget.config", Some("<add key=\"n\" value=\"https://api.nuget.org/v3/index.json\" />"), Nothing),
        ("nuget.config", Some("<add key=\"n\" value=\"https://nuget.corp.example/v3/index.json\" />"), All),
        ("NuGet.config", Some("<add key=\"n\" value=\"../packages\" />"), All),
        ("nuget.config", None, All),
        (
            "src/App/App.csproj",
            Some(
                "<RestoreSources>https://api.nuget.org/v3/index.json;https://nuget.corp.example/</RestoreSources>",
            ),
            All,
        ),
        (
            "Directory.Build.props",
            Some("<RestoreAdditionalProjectSources>$(Feed)</RestoreAdditionalProjectSources>"),
            All,
        ),
        (
            "src/App/App.csproj",
            Some("<ProjectReference Include=\"..\\Lantern\\Lantern.Json.csproj\" />"),
            All,
        ),
        ("src/App/App.csproj", Some("<ProjectReference Include=\"..\\Other\\Other.csproj\" />"), Nothing),
        (
            "src/App/App.csproj",
            Some("<Reference Include=\"Lantern, Version=1.0\"><HintPath>libs/L.dll</HintPath></Reference>"),
            All,
        ),
        (
            "src/App/App.csproj",
            Some("<PackageReference Include=\"Lantern.Json\" Version=\"1.0.0\" />"),
            Nothing,
        ),
        ("src/Lantern/Json/Other.cs", Some("namespace Other;"), All),
    ],
};

/// The link that a click on `name` has in a project of `acme` with these signs.
fn link(project: &Project, import: &str, name: &str, signs: &[usize]) -> Option<String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("above/repo");
    let mut files: BTreeMap<&str, String> = BTreeMap::new();
    files.insert(project.from, format!("{}{import}\nlet x = {name};\n", project.text));
    let is_gone =
        |file: &str| signs.iter().any(|ix| project.signs[*ix].0 == file && project.signs[*ix].1.is_none());
    for (file, text, _) in signs.iter().map(|ix| project.signs[*ix]) {
        *files.entry(file).or_default() += &format!("{}\n", text.unwrap_or_default());
    }
    for (file, text) in &files {
        let at = root.join(file);
        if is_gone(file) {
            let away = dir.path().join("away").join(file);
            put(away.clone(), text);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(away, at).unwrap();
        } else {
            put(at, text);
        }
    }
    assert!(git_ok(&root, &["init", "-q"]));
    assert!(git_ok(&root, &["remote", "add", "origin", "git@github.com:acme/feed.git"]));
    assert!(git_ok(&root, &["add", "-A"]));
    let ctx = Ctx {
        from_dir: root.join(Path::new(project.from).parent().unwrap()),
        root,
        home: Some(dir.path().join("home")),
        machine: dir.path().join("machine"),
        env: BTreeMap::from(
            [("JAVA_HOME", "java"), ("DOTNET_ROOT", "dotnet")]
                .map(|(name, folder)| (name.to_string(), dir.path().join(folder).display().to_string())),
        ),
        shell: Default::default(),
        cache: dir.path().join("cache"),
    };
    let got = resolve_in(&ctx, project.from, name, None, 24).expect("the import is read");
    assert!(got.found.is_empty(), "nothing of it is on this machine");
    got.miss.expect("so it says that").docs
}

/// Which signs a case has: of those for one file, none stands beside one that leads out of the project.
fn chosen(project: &Project, asked: &[prop::sample::Index]) -> Vec<usize> {
    let mut all: Vec<usize> = asked.iter().map(|ix| ix.index(project.signs.len())).collect();
    all.sort_unstable();
    all.dedup();
    all
}

fn check(project: &Project, which: u8, asked: &[prop::sample::Index]) -> Result<(), TestCaseError> {
    let signs = chosen(project, asked);
    let is_private = signs.iter().any(|ix| project.signs[*ix].2 == All);
    let own = project.own[usize::from(which) % project.own.len()];
    let (import, name, expected) = match which {
        0 => (project.known[0], project.known[1], Some(project.known[2])),
        1..=3 => (own[0], own[1], None),
        _ => (project.public[0], project.public[1], (!is_private).then_some(project.public[2])),
    };
    let got = link(project, import, name, &signs);
    let said: Vec<_> = signs.iter().map(|ix| project.signs[*ix]).collect();
    prop_assert_eq!(got.as_deref(), expected, "{} with {:?}", import, said);
    Ok(())
}

/// Each case makes a repository.
fn config() -> ProptestConfig {
    ProptestConfig { cases: oracle::config().cases / 16, ..oracle::config() }
}

fn some_signs() -> impl Strategy<Value = Vec<prop::sample::Index>> {
    prop::collection::vec(any::<prop::sample::Index>(), 0..4)
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn java_links_what_may_not_be_private(which in 0..10u8, signs in some_signs()) {
        check(&JAVA, which, &signs)?;
    }

    #[test]
    fn kotlin_links_what_may_not_be_private(which in 0..10u8, signs in some_signs()) {
        check(&KOTLIN, which, &signs)?;
    }

    #[test]
    fn swift_links_what_may_not_be_private(which in 0..10u8, signs in some_signs()) {
        check(&SWIFT, which, &signs)?;
    }

    #[test]
    fn csharp_links_what_may_not_be_private(which in 0..10u8, signs in some_signs()) {
        check(&CSHARP, which, &signs)?;
    }
}

#[test]
fn a_link_too_many_is_seen() {
    // A project whose table says nothing of a private registry that it has.
    const WRONG: Project = Project {
        signs: &[("build.gradle", Some("maven { url 'https://nexus.corp.example/all' }"), Nothing)],
        ..JAVA
    };
    let ix = any::<prop::sample::Index>().new_tree(&mut Default::default()).unwrap().current();
    assert!(check(&WRONG, 5, &[ix]).is_err());
    assert!(check(&WRONG, 5, &[]).is_ok());
}
