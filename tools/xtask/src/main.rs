use std::{
    env, fs,
    process::{Command, Stdio, exit},
};

fn run(program: &str, args: &[&str]) {
    run_inner(program, args, None);
}

fn run_with_env(program: &str, args: &[&str], key: &str, value: &str) {
    run_inner(program, args, Some((key, value)));
}

fn run_inner(program: &str, args: &[&str], extra_env: Option<(&str, &str)>) {
    eprintln!("+ {} {}", program, args.join(" "));
    let mut command = Command::new(program);
    command.args(args);
    if let Some((key, value)) = extra_env {
        command.env(key, value);
    }
    if args.first() == Some(&"metadata") {
        command.stdout(Stdio::null());
    }
    let status = command.status().unwrap_or_else(|error| {
        eprintln!("cannot run {program}: {error}");
        exit(1)
    });
    if !status.success() {
        exit(status.code().unwrap_or(1));
    }
}

fn contains(path: &str, expected: &str) {
    let content = fs::read_to_string(path).unwrap_or_else(|error| {
        eprintln!("cannot read {path}: {error}");
        exit(1)
    });
    if !content.contains(expected) {
        eprintln!("{path} is missing {expected}");
        exit(1);
    }
}

fn format_changed_rust() {
    let base = Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|base| base.trim().to_owned());
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("git rev-parse failed");
    let head = String::from_utf8(head.stdout).expect("git returned invalid UTF-8");
    let base = match base {
        Some(base) if base != head.trim() => base,
        _ => "HEAD^".to_owned(),
    };
    let output = Command::new("git")
        .args([
            "diff",
            "--name-only",
            "--diff-filter=ACMR",
            &base,
            "HEAD",
            "--",
            "*.rs",
        ])
        .output()
        .expect("git diff failed");
    if !output.status.success() {
        eprintln!(
            "git diff failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        exit(1);
    }
    let paths = String::from_utf8(output.stdout).expect("git returned invalid UTF-8");
    let mut args = vec![
        "--check",
        "--edition",
        "2024",
        "--config",
        "skip_children=true",
    ];
    args.extend(paths.lines());
    if args.len() > 5 {
        run("rustfmt", &args);
    }
}

fn release_check(full_suite: bool) {
    format_changed_rust();
    run(
        "cargo",
        &["metadata", "--locked", "--no-deps", "--format-version", "1"],
    );
    run("npm", &["ci"]);
    run("uv", &["run", "--no-project", "scripts/verify_fixtures.py"]);
    run(
        "uv",
        &[
            "run",
            "--no-project",
            "scripts/verify_readability_resources.py",
        ],
    );

    let manifest = fs::read_to_string("Cargo.toml").unwrap();
    let version = manifest
        .lines()
        .find_map(|line| {
            line.strip_prefix("version = \"")
                .and_then(|value| value.strip_suffix('"'))
        })
        .expect("Cargo.toml package version missing");
    contains("package.json", &format!("\"version\": \"{version}\""));
    contains("package-lock.json", &format!("\"version\": \"{version}\""));
    contains(
        "Cargo.lock",
        &format!("name = \"narrative-lens\"\nversion = \"{version}\""),
    );
    for path in ["README.md", "docs/INTEGRATION.md"] {
        contains(path, &format!("narrative-lens = \"{version}\""));
    }
    contains("SECURITY.md", &format!("| {version} | Yes |"));

    run(
        "cargo",
        &[
            "run",
            "--locked",
            "--features",
            "bindings",
            "--bin",
            "export-contracts",
            "--",
            "--check",
        ],
    );
    run(
        "cargo",
        &[
            "clippy",
            "--locked",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ],
    );
    run("npm", &["run", "build", "--", "--", "--locked"]);
    run("npm", &["test"]);
    run("npm", &["run", "test:types"]);
    run("npm", &["run", "test:contracts"]);
    run("npm", &["run", "test:package"]);
    if full_suite {
        run(
            "npx",
            &[
                "--no-install",
                "napi",
                "build",
                "--platform",
                "--no-js",
                "--features",
                "node-api,onnx",
                "--",
                "--locked",
            ],
        );
        run_with_env(
            "node",
            &["--test", "tests/node/model_profiles.test.cjs"],
            "NARRATIVE_LENS_REQUIRE_NODE_MODELS",
            "1",
        );
    }
    run(
        "cargo",
        &[
            "run",
            "--locked",
            "--features",
            "bindings",
            "--example",
            "manuscript",
        ],
    );
    run("npm", &["run", "test:examples"]);
    run(
        "cargo",
        &[
            "publish",
            "--locked",
            "--dry-run",
            "--package",
            "narrative-lens",
        ],
    );

    if full_suite {
        run("cargo", &["test", "--locked", "--workspace"]);
        run(
            "cargo",
            &["test", "--locked", "--workspace", "--all-features"],
        );
    }
}

fn main() {
    match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [command] if command == "release-check" => release_check(false),
        [command, flag] if command == "release-check" && flag == "--full-suite" => {
            release_check(true)
        }
        _ => {
            eprintln!("usage: cargo xtask release-check [--full-suite]");
            exit(2);
        }
    }
}
