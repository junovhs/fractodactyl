//! Exercise the actual workspace check entry point and the independent CLI
//! consumer of its saved graphs. No display server or browser is required.
use fd_samples::{Column, Reader};
use std::{path::Path, process::Command};

fn run(command: &mut Command) -> std::process::Output {
    let output = command.output().expect("start command");
    assert!(
        output.status.success(),
        "{command:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

#[test]
fn arbitrary_looks_edit_save_and_render_identically_in_cli() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let viewer = Path::new(env!("CARGO_BIN_EXE_fd-viewer"));
    let fd = std::env::var_os("FD_TEST_FD")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| viewer.with_file_name(if cfg!(windows) { "fd.exe" } else { "fd" }));
    assert!(
        fd.is_file(),
        "build fd-cli before this test, or set FD_TEST_FD"
    );
    let output = std::env::temp_dir().join(format!("fd-styl14-{}", std::process::id()));
    std::fs::create_dir_all(&output).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(output.clone());

    let mut reader =
        Reader::open(&root.join("crates/fd-shade/src/gpu/frozen/fixture.fds")).unwrap();
    let mut samples = reader.read(reader.header.columns).unwrap();
    let header = reader.header.clone();
    let no_stripe = output.join("no-stripe.fds");
    fd_samples::write(
        std::fs::File::create(&no_stripe).unwrap(),
        &header,
        &samples,
    )
    .unwrap();
    let mut header = header;
    header.columns = header.columns.with(Column::Stripe);
    samples.stripe = Some((0..header.count()).map(|i| (i % 97) as f32 / 96.).collect());
    let input = output.join("samples.fds");
    fd_samples::write(std::fs::File::create(&input).unwrap(), &header, &samples).unwrap();
    let original_samples = std::fs::read(&input).unwrap();

    for name in ["fire", "metallic"] {
        let graph = root.join(format!("tools/research/looks/probes/{name}.style"));
        let graph_before = std::fs::read(&graph).unwrap();
        let out = output.join(name);
        let result = run(Command::new(viewer)
            .args(["--style", "--check", "--samples"])
            .arg(&input)
            .arg("--style-look")
            .arg(&graph)
            .arg("--style-output")
            .arg(&out));
        assert!(String::from_utf8_lossy(&result.stdout).contains("saved_replay_equal true"));
        for stem in ["opened-look", "edited-look"] {
            let cli_png = out.join(format!("{stem}-cli.png"));
            run(Command::new(&fd)
                .args(["style", "render"])
                .arg(out.join(format!("{stem}.style")))
                .arg(&input)
                .arg("-o")
                .arg(&cli_png)
                .args(["--zoom", "1", "--unresolved", "interior"]));
            assert_eq!(
                std::fs::read(out.join(format!("{stem}.png"))).unwrap(),
                std::fs::read(cli_png).unwrap(),
                "{name} {stem}: CLI must reproduce the preview"
            );
        }
        assert_ne!(
            std::fs::read(out.join("opened-look.png")).unwrap(),
            std::fs::read(out.join("edited-look.png")).unwrap(),
            "{name}: edits must actually reach the preview"
        );
        assert_eq!(std::fs::read(&graph).unwrap(), graph_before);
    }
    let missing = Command::new(viewer)
        .args(["--style", "--check", "--samples"])
        .arg(&no_stripe)
        .arg("--style-look")
        .arg(root.join("tools/research/looks/probes/metallic.style"))
        .arg("--style-output")
        .arg(output.join("missing"))
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("missing sample columns: Stripe"));
    assert_eq!(std::fs::read(&input).unwrap(), original_samples);
}

#[test]
fn random_place_generates_the_open_graphs_columns() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::env::temp_dir().join(format!("fd-styl15-{}", std::process::id()));
    let result = run(Command::new(env!("CARGO_BIN_EXE_fd-viewer"))
        .args(["--style", "--check", "--random-seed", "42", "--style-look"])
        .arg(root.join("tools/research/looks/probes/metallic.style"))
        .arg("--style-output")
        .arg(&output));
    assert!(String::from_utf8_lossy(&result.stdout).contains("style_random_place seconds"));
    let mut reader = Reader::open(&output.join("random.fds")).unwrap();
    assert_eq!(reader.header.ss, 2);
    assert_eq!(reader.header.pixels(), (320, 180));
    let samples = reader.read(reader.header.columns).unwrap();
    assert!(samples.stripe.is_some());
    assert!(samples.de.is_some());
    assert!(samples.normal.is_some());
    assert!(
        samples.nu.is_none(),
        "unused columns should not be rendered"
    );
    std::fs::remove_dir_all(output).unwrap();
}
