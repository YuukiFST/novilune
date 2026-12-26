//! Build output is removed only beside the manifest that can bring it back.

use std::fs;

use crate::sandbox::Sandbox;

const PROJECTS: &str = "D/Projects";

#[test]
fn folders_without_a_manifest_are_untouched() {
    let sandbox = Sandbox::new();
    let folders = [
        "archery/target/scores.xlsx",
        "history/node_modules/paper.docx",
        "recipes/build/cake.txt",
        "garage/bin/Release/manual.pdf",
        "band/Library/song.wav",
        "trip/venv/plan.txt",
        "tapes/__pycache__/tape.wav",
    ];
    for file in folders {
        sandbox.file(&format!("{PROJECTS}/{file}"), 400);
        sandbox.file(&format!("C/Users/me/Documents/{file}"), 400);
    }

    sandbox.clean(&["--all"]);

    for file in folders {
        assert!(sandbox.has(&format!("{PROJECTS}/{file}")), "{file}");
        assert!(sandbox.has(&format!("C/Users/me/Documents/{file}")), "{file}");
    }
}

#[test]
fn an_idle_project_is_cleaned_and_an_active_one_waits() {
    let sandbox = Sandbox::new();
    for (project, days) in [("idle", 60), ("active", 1)] {
        for file in ["Cargo.toml", "src/main.rs"] {
            sandbox.file(&format!("{PROJECTS}/{project}/{file}"), days);
        }
        sandbox.file(&format!("{PROJECTS}/{project}/target/debug/app.exe"), 60);
    }

    sandbox.clean(&[]);

    assert!(!sandbox.has(&format!("{PROJECTS}/idle/target")));
    assert!(sandbox.has(&format!("{PROJECTS}/idle/src/main.rs")));
    assert!(sandbox.has(&format!("{PROJECTS}/active/target/debug/app.exe")));
}

#[test]
fn node_modules_goes_only_when_chosen() {
    let sandbox = Sandbox::new();
    let project = format!("{PROJECTS}/shop");
    for file in ["package.json", "package-lock.json", "src/index.ts"] {
        sandbox.file(&format!("{project}/{file}"), 2);
    }
    sandbox.file(&format!("{project}/node_modules/react/index.js"), 2);

    sandbox.clean(&[]);
    assert!(sandbox.has(&format!("{project}/node_modules/react/index.js")));

    let item =
        sandbox.scan().into_iter().find(|item| item["project"]["ecosystem"] == "Node").unwrap();
    assert_eq!(item["cost"], "download");
    sandbox.clean(&["--only", item["key"].as_str().unwrap()]);
    assert!(!sandbox.has(&format!("{project}/node_modules")));
    assert!(sandbox.has(&format!("{project}/src/index.ts")));
}

#[test]
fn an_idle_project_without_a_lockfile_keeps_node_modules() {
    let sandbox = Sandbox::new();
    let project = format!("{PROJECTS}/legacy");
    sandbox.file(&format!("{project}/package.json"), 300);
    sandbox.file(&format!("{project}/node_modules/left-pad/index.js"), 300);

    sandbox.clean(&[]);

    assert!(sandbox.has(&format!("{project}/node_modules/left-pad/index.js")));
}

#[test]
fn the_modules_of_an_installed_program_are_not_a_project() {
    let sandbox = Sandbox::new();
    let program = format!("{PROJECTS}/PaintApp");
    sandbox.file(&format!("{program}/PaintApp.exe"), 300);
    sandbox.file(&format!("{program}/resources/app/package.json"), 300);
    sandbox.file(&format!("{program}/resources/app/node_modules/ui/a.js"), 300);

    sandbox.clean(&["--all"]);

    assert!(sandbox.has(&format!("{program}/resources/app/node_modules/ui/a.js")));
}

#[test]
fn python_caches_of_a_project_are_one_item_and_the_environment_another() {
    let sandbox = Sandbox::new();
    let project = format!("{PROJECTS}/api");
    for file in [
        "requirements.txt",
        "main.py",
        "__pycache__/main.pyc",
        "jobs/mail.py",
        "jobs/__pycache__/mail.pyc",
        ".pytest_cache/README.md",
        ".venv/pyvenv.cfg",
        ".venv/Lib/site.py",
    ] {
        sandbox.file(&format!("{project}/{file}"), 90);
    }

    let mut names: Vec<_> = sandbox
        .scan()
        .into_iter()
        .map(|item| item["project"]["ecosystem"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["Python", "Python venv"]);

    sandbox.clean(&[]);

    assert!(!sandbox.has(&format!("{project}/__pycache__")));
    assert!(!sandbox.has(&format!("{project}/jobs/__pycache__")));
    assert!(!sandbox.has(&format!("{project}/.pytest_cache")));
    assert!(sandbox.has(&format!("{project}/jobs/mail.py")));
    assert!(sandbox.has(&format!("{project}/.venv/Lib/site.py")));
}

#[test]
fn only_generated_parts_of_dotnet_unity_and_terraform_go() {
    let sandbox = Sandbox::new();
    let output = [
        "billing/obj/a.dll",
        "billing/bin/Debug/a.dll",
        "game/Library/a",
        "game/Temp/a",
        "infra/.terraform/providers/a.exe",
    ];
    let source = [
        "billing/Billing.csproj",
        "billing/bin/tools/keep.exe",
        "game/Assets/hero.png",
        "game/ProjectSettings/ProjectVersion.txt",
        "infra/main.tf",
        "infra/.terraform/terraform.tfstate",
    ];
    for file in output.iter().chain(&source) {
        sandbox.file(&format!("{PROJECTS}/{file}"), 90);
    }

    sandbox.clean(&["--group", "projects"]);

    for file in output {
        assert!(!sandbox.has(&format!("{PROJECTS}/{file}")), "{file}");
    }
    for file in source {
        assert!(sandbox.has(&format!("{PROJECTS}/{file}")), "{file}");
    }
}

#[test]
fn projects_are_found_in_folders_named_in_the_settings() {
    let sandbox = Sandbox::new();
    sandbox.file("D/lab/tide/Cargo.toml", 60);
    sandbox.file("D/lab/tide/target/debug/tide.exe", 60);
    assert!(sandbox.scan().is_empty());

    let settings = sandbox.path("C/Users/me/AppData/Local/Novilune/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let roots = serde_json::json!({ "project_roots": [sandbox.path("D/lab")] });
    fs::write(settings, roots.to_string()).unwrap();

    assert_eq!(sandbox.scan().len(), 1);
}
