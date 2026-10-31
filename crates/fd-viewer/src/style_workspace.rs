//! Native Dioxus controls over the ONE persistent WGSL styling implementation.
use crate::style_gradients::GradientField;
use crate::style_widgets::{ColorField, DirectionField, NumberField};
use base64::Engine;
use dioxus::prelude::*;
use fd_shade::style::{
    render::{columns, StyleRenderer},
    Graph, InputValue,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::Duration,
};

const GRAPH: &str = include_str!("../../../looks/styles/workbench.style");
const PRESETS: &str = include_str!("../../../looks/styles/workbench-presets.json");
static INITIAL: OnceLock<String> = OnceLock::new();
static INITIAL_LOOK: OnceLock<(String, BTreeMap<String, f32>)> = OnceLock::new();
static CAMERAS: OnceLock<Vec<fd_samples::View>> = OnceLock::new();

#[derive(Clone, Deserialize)]
struct Preset {
    name: String,
    description: String,
    settings: BTreeMap<String, f32>,
    #[serde(default)]
    graph: Option<String>,
}
fn preset_graph(p: &Preset) -> &'static str {
    match p.graph.as_deref() {
        Some("cobalt-gold") => include_str!("../../../looks/styles/cobalt-gold.style"),
        Some("cobalt-ivory") => include_str!("../../../looks/styles/cobalt-ivory.style"),
        None => GRAPH,
        Some(name) => panic!("unknown bundled look {name}"),
    }
}
fn presets() -> Vec<Preset> {
    serde_json::from_str(PRESETS).expect("embedded styling presets")
}
fn defaults() -> BTreeMap<String, f32> {
    Graph::parse(GRAPH)
        .and_then(|g| g.compile())
        .expect("embedded material graph")
        .parameters
        .into_iter()
        .collect()
}
fn load_look(path: &std::path::Path) -> Result<(String, BTreeMap<String, f32>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let graph = Graph::parse(&text)?;
    graph.compile()?;
    let imported = graph
        .inputs()?
        .into_iter()
        .filter_map(|(name, value)| {
            if let InputValue::Parameter { value, .. } = value {
                Some((name, value))
            } else {
                None
            }
        })
        .collect();
    Ok((text, imported))
}
fn settings(p: &Preset) -> BTreeMap<String, f32> {
    let mut v: BTreeMap<_, _> = Graph::parse(preset_graph(p))
        .expect("bundled look")
        .compile()
        .expect("bundled look")
        .parameters
        .into_iter()
        .collect();
    v.extend(p.settings.clone());
    v
}
fn export(graph: &str, values: &BTreeMap<String, f32>) -> String {
    graph
        .lines()
        .map(|line| {
            let mut fields: Vec<_> = line.split_whitespace().map(String::from).collect();
            if fields.len() >= 4 && fields[1] == "=" && fields[2] == "param" {
                if let Some(value) = values.get(&fields[0]) {
                    fields[3] = value.to_string();
                    return fields.join(" ");
                }
            }
            line.into()
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn replace_literal(graph: &str, name: &str, literal: &str) -> String {
    graph
        .lines()
        .map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() >= 3 && fields[0] == name && fields[1] == "=" {
                format!("{name} = {literal}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

#[derive(Clone)]
struct NumberControl {
    name: String,
    label: String,
    group: String,
    min: f32,
    max: f32,
    step: f32,
    /// None means a uniform parameter; vectors edit the graph literal.
    axis: Option<usize>,
    value: f32,
}

fn input_group(name: &str, fallback: &str) -> String {
    name.split_once('_')
        .filter(|(prefix, _)| !prefix.is_empty())
        .map_or_else(
            || fallback.into(),
            |(prefix, _)| {
                let mut chars = prefix.chars();
                chars.next().unwrap().to_uppercase().collect::<String>() + chars.as_str()
            },
        )
}

fn number_controls(inputs: &[(String, InputValue)]) -> Vec<NumberControl> {
    let mut controls = Vec::new();
    for (name, input) in inputs {
        match input {
            InputValue::Parameter { value, range } => {
                let known = CONTROLS.iter().find(|c| c.name == name);
                // Include negative defaults rather than silently clamping them to zero.
                let [min, max] = range.unwrap_or_else(|| {
                    known.map_or([value.min(0.) * 2., (2. * value.abs()).max(1.)], |c| {
                        [c.min, c.max]
                    })
                });
                controls.push(NumberControl {
                    name: name.clone(),
                    label: known.map_or_else(|| name.replace('_', " "), |c| c.label.into()),
                    group: known
                        .map_or_else(|| input_group(name, "Parameters"), |c| c.group.into()),
                    min,
                    max,
                    step: if range.is_none() {
                        known.map_or((max - min) / 200., |c| c.step)
                    } else {
                        (max - min) / 200.
                    },
                    axis: None,
                    value: *value,
                });
            }
            InputValue::Vector(vector) => {
                for (axis, value) in vector.iter().enumerate() {
                    controls.push(NumberControl {
                        name: name.clone(),
                        label: format!("{} · {}", name.replace('_', " "), ["X", "Y"][axis]),
                        group: input_group(name, "Vectors"),
                        min: -1.,
                        max: 1.,
                        step: 0.01,
                        axis: Some(axis),
                        value: *value,
                    });
                }
            }
            InputValue::Color(_) | InputValue::Gradient(_) => {}
        }
    }
    controls
}

fn edit_vector(graph: &str, name: &str, axis: usize, value: f32) -> Result<String, String> {
    let inputs = Graph::parse(graph)?.inputs()?;
    let vector = inputs
        .iter()
        .find(|(n, _)| n == name)
        .ok_or("missing vector")?;
    let InputValue::Vector(mut xy) = vector.1 else {
        return Err("expected vector".into());
    };
    xy[axis] = value;
    Ok(replace_literal(
        graph,
        name,
        &format!("vector {} {}", xy[0], xy[1]),
    ))
}

#[derive(Clone, Copy)]
struct Control {
    name: &'static str,
    label: &'static str,
    group: &'static str,
    min: f32,
    max: f32,
    step: f32,
}
const CONTROLS: &[Control] = &[
    Control {
        name: "fold_frequency",
        label: "Fold frequency",
        group: "Shape",
        min: 0.01,
        max: 0.7,
        step: 0.005,
    },
    Control {
        name: "fold_depth",
        label: "Fold depth",
        group: "Shape",
        min: 0.,
        max: 8.,
        step: 0.05,
    },
    Control {
        name: "detail_frequency",
        label: "Crease frequency",
        group: "Shape",
        min: 0.05,
        max: 3.,
        step: 0.025,
    },
    Control {
        name: "detail_strength",
        label: "Crease strength",
        group: "Shape",
        min: 0.,
        max: 2.,
        step: 0.025,
    },
    Control {
        name: "phase",
        label: "Fold offset",
        group: "Shape",
        min: 0.,
        max: 1.,
        step: 0.005,
    },
    Control {
        name: "cavity",
        label: "Groove darkness",
        group: "Shape",
        min: 0.,
        max: 1.,
        step: 0.01,
    },
    Control {
        name: "light_angle",
        label: "Light direction",
        group: "Light & material",
        min: -std::f32::consts::PI,
        max: std::f32::consts::PI,
        step: 0.025,
    },
    Control {
        name: "light_height",
        label: "Light elevation",
        group: "Light & material",
        min: 0.05,
        max: 3.,
        step: 0.025,
    },
    Control {
        name: "ambient",
        label: "Shadow fill",
        group: "Light & material",
        min: 0.,
        max: 0.5,
        step: 0.01,
    },
    Control {
        name: "surface_gain",
        label: "Surface brightness",
        group: "Light & material",
        min: 0.,
        max: 3.,
        step: 0.025,
    },
    Control {
        name: "gloss",
        label: "Highlight tightness",
        group: "Light & material",
        min: 2.,
        max: 96.,
        step: 1.,
    },
    Control {
        name: "metal",
        label: "Surface sheen",
        group: "Light & material",
        min: 0.,
        max: 3.,
        step: 0.025,
    },
    Control {
        name: "cool_hue",
        label: "Blue → violet",
        group: "Color & emission",
        min: 0.,
        max: 1.,
        step: 0.01,
    },
    Control {
        name: "warm_hue",
        label: "Gold → rose",
        group: "Color & emission",
        min: 0.,
        max: 1.,
        step: 0.01,
    },
    Control {
        name: "cool_gain",
        label: "Cool backlight",
        group: "Color & emission",
        min: 0.,
        max: 4.,
        step: 0.025,
    },
    Control {
        name: "warm_gain",
        label: "Warm edge light",
        group: "Color & emission",
        min: 0.,
        max: 5.,
        step: 0.025,
    },
    Control {
        name: "edge_width",
        label: "Warm edge width · px",
        group: "Color & emission",
        min: 0.02,
        max: 3.,
        step: 0.02,
    },
    Control {
        name: "atmosphere_width",
        label: "Backlight reach · px",
        group: "Mist",
        min: 1.,
        max: 150.,
        step: 1.,
    },
    Control {
        name: "mist_radius",
        label: "Curved spread · px",
        group: "Mist",
        min: 0.,
        max: 24.,
        step: 0.25,
    },
    Control {
        name: "mist_gain",
        label: "Mist brightness",
        group: "Mist",
        min: 0.,
        max: 3.,
        step: 0.025,
    },
    Control {
        name: "exposure",
        label: "Exposure",
        group: "Finish",
        min: 0.1,
        max: 4.,
        step: 0.025,
    },
];

#[derive(Clone)]
struct Request {
    id: u64,
    source: String,
    graph: String,
    values: BTreeMap<String, f32>,
}
struct Reply {
    id: u64,
    result: Result<(Vec<u8>, String), String>,
}
#[derive(Clone)]
struct Worker {
    send: mpsc::Sender<Request>,
    receive: Arc<Mutex<mpsc::Receiver<Reply>>>,
}
struct Controller {
    source: String,
    graph: String,
    renderer: Option<StyleRenderer>,
    parameters: BTreeSet<String>,
    generated: Option<crate::style_places::Preview>,
    generated_key: String,
}
impl Controller {
    fn new() -> Self {
        Self {
            source: String::new(),
            graph: String::new(),
            renderer: None,
            parameters: BTreeSet::new(),
            generated: None,
            generated_key: String::new(),
        }
    }
    fn frame(
        &mut self,
        source: &str,
        graph: &str,
        values: &BTreeMap<String, f32>,
    ) -> Result<(fd_shade::Rgb8, String), String> {
        let settings = if source.starts_with("@random:") {
            crate::style_places::sampling_values(graph, values)?
        } else {
            BTreeMap::new()
        };
        if self.renderer.is_none()
            || self.source != source
            || self.graph != graph
            || (source.starts_with("@random:")
                && self
                    .generated
                    .as_ref()
                    .is_some_and(|p| p.settings != settings))
        {
            let compiled = Graph::parse(graph)?.compile_for_editing()?;
            let required = columns(&compiled);
            // Most drags alter only literals. Try uniforms before loading,
            // cloning or uploading any sample raster.
            let reused = self.source == source
                && self
                    .generated
                    .as_ref()
                    .is_none_or(|p| p.settings == settings)
                && self
                    .renderer
                    .as_mut()
                    .is_some_and(|r| r.update_literals(&compiled));
            if reused {
                self.graph = graph.into();
            } else {
                let (header, samples) = if let Some(seed) = source.strip_prefix("@random:") {
                    let (seed, width) = seed.split_once(':').unwrap_or((seed, "320"));
                    let seed = seed.parse::<u64>().map_err(|e| e.to_string())?;
                    let width = width.parse::<u32>().map_err(|e| e.to_string())?;
                    let path = CAMERAS.get_or_init(|| {
                        crate::style_places::cameras(crate::style_places::PATH)
                            .expect("bundled cameras")
                    });
                    if self.generated_key != source
                        || self.generated.as_ref().is_none_or(|p| {
                            p.settings != settings
                                || required.iter().any(|c| !p.header.columns.has(c))
                        })
                    {
                        let view = if self.generated_key == source {
                            self.generated.as_ref().unwrap().header.view.clone()
                        } else {
                            crate::style_places::choose(path, seed)
                        };
                        self.generated = Some(crate::style_places::render_size(
                            &view,
                            &compiled,
                            settings,
                            [width, width * 9 / 16],
                        )?);
                        self.generated_key = source.to_string();
                    }
                    let preview = self.generated.as_ref().unwrap();
                    (preview.header.clone(), preview.samples.clone())
                } else {
                    let mut reader = fd_samples::Reader::open(std::path::Path::new(source))
                        .map_err(|e| e.to_string())?;
                    let missing = required
                        .iter()
                        .filter(|&c| !reader.header.columns.has(c))
                        .map(|c| format!("{c:?}"))
                        .collect::<Vec<_>>();
                    if !missing.is_empty() {
                        return Err(format!("This look needs missing sample columns: {}. Open samples rendered with these columns.", missing.join(", ")));
                    }
                    let samples = reader.read(required).map_err(|e| e.to_string())?;
                    (reader.header, samples)
                };
                let parameters = compiled
                    .parameters
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect();
                let renderer = match &self.renderer {
                    Some(renderer) => renderer.rebuild(compiled, &header, &samples)?,
                    None => StyleRenderer::new(compiled, &header, &samples)?,
                };
                self.renderer = Some(renderer);
                self.parameters = parameters;
                self.source = source.into();
                self.graph = graph.into();
            }
        }
        let renderer = self.renderer.as_mut().unwrap();
        for (name, value) in values {
            if self.parameters.contains(name) {
                renderer.set_parameter(name, *value)?;
            }
        }
        renderer.set_reconstruction(1.0, [0.5, 0.5])?;
        let image = renderer.frame(0., true)?;
        let s = &renderer.stats;
        let mut text = format!(
            "{} × {} · {:.1} ms shading · {} passes · {:.1} MiB buffers · {} sample upload",
            image.w,
            image.h,
            s.frame_seconds * 1000.,
            s.dispatches,
            s.working_bytes as f64 / 1048576.,
            s.sample_uploads
        );
        if source.starts_with("@random:") {
            if let Some(preview) = &self.generated {
                let v = &preview.header.view;
                text.push_str(&format!(
                    "\nSamples {:.2} s\nre {}\nim {}\nwidth {}",
                    preview.seconds, v.center_re, v.center_im, v.width
                ));
            }
        }
        Ok((image, text))
    }
}
impl Worker {
    fn new() -> Self {
        let (send, receiver) = mpsc::channel::<Request>();
        let (results, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut controller = Controller::new();
            while let Ok(mut request) = receiver.recv() {
                // Coalesce drag events. Only one GPU evaluation is in flight.
                while let Ok(newer) = receiver.try_recv() {
                    request = newer;
                }
                let result = controller
                    .frame(&request.source, &request.graph, &request.values)
                    .map(|(image, stats)| (fd_shade::png(&image), stats));
                if results
                    .send(Reply {
                        id: request.id,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            send,
            receive: Arc::new(Mutex::new(receive)),
        }
    }
}

/// Launch the native material workspace, or verify its shared renderer without a window.
pub(crate) fn run(
    source: Option<PathBuf>,
    look: Option<PathBuf>,
    check: bool,
    output: Option<PathBuf>,
    path: Option<PathBuf>,
    random_seed: Option<u64>,
) -> Result<(), String> {
    let path = path
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| crate::style_places::PATH.into());
    let _ = CAMERAS.set(crate::style_places::cameras(&path)?);
    if let Some(path) = look {
        let _ = INITIAL_LOOK.set(load_look(&path)?);
    }
    if check {
        let source = if let Some(seed) = random_seed {
            let graph = INITIAL_LOOK.get().map_or(GRAPH, |(g, _)| g.as_str());
            let compiled = Graph::parse(graph)?.compile()?;
            let view = crate::style_places::choose(CAMERAS.get().unwrap(), seed);
            let settings = crate::style_places::sampling_values(graph, &BTreeMap::new())?;
            let preview = crate::style_places::render(&view, &compiled, settings)?;
            let out = output
                .clone()
                .unwrap_or_else(|| std::env::temp_dir().join("fd-style-check"));
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            let file = out.join("random.fds");
            fd_samples::write(
                std::fs::File::create(&file).map_err(|e| e.to_string())?,
                &preview.header,
                &preview.samples,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "style_random_place seconds {:.3} re {} im {} width {}",
                preview.seconds, view.center_re, view.center_im, view.width
            );
            Some(file)
        } else {
            source
        };
        return check_workspace(
            source.ok_or("--style --check needs --samples INPUT.fds")?,
            output,
        );
    }
    if output.is_some() {
        return Err("--style-output requires --check".into());
    }
    let _ = INITIAL.set(
        random_seed
            .map(|seed| format!("@random:{seed}"))
            .or_else(|| source.map(|p| p.to_string_lossy().into_owned()))
            .unwrap_or_default(),
    );
    let window = dioxus::desktop::WindowBuilder::new()
        .with_title("Fractodactyl · Styling")
        .with_maximized(true)
        .with_inner_size(dioxus::desktop::LogicalSize::new(1440., 960.))
        .with_min_inner_size(dioxus::desktop::LogicalSize::new(940., 640.));
    dioxus::LaunchBuilder::desktop()
        .with_cfg(
            dioxus::desktop::Config::new()
                .with_window(window)
                .with_menu(None),
        )
        .launch(Workspace);
    Ok(())
}

#[component]
fn Workspace() -> Element {
    use_context_provider(|| crate::style_widgets::ColorHistory(Signal::new(Vec::new())));
    let worker = use_hook(Worker::new);
    let mut source = use_signal(|| INITIAL.get().cloned().unwrap_or_default());
    let mut preview_width = use_signal(|| 320u32);
    let mut values = use_signal(|| {
        INITIAL_LOOK
            .get()
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| settings(&presets()[0]))
    });
    let mut graph = use_signal(|| {
        INITIAL_LOOK
            .get()
            .map(|(g, _)| g.clone())
            .unwrap_or_else(|| preset_graph(&presets()[0]).to_string())
    });
    let mut baseline = use_signal(|| graph.peek().clone());
    let reset_inputs = use_memo(move || {
        Graph::parse(&baseline())
            .and_then(|g| g.inputs())
            .unwrap_or_default()
            .into_iter()
            .collect::<BTreeMap<_, _>>()
    });
    let mut selected = use_signal(|| {
        if INITIAL_LOOK.get().is_some() {
            usize::MAX
        } else {
            0
        }
    });
    let inputs = use_memo(move || {
        Graph::parse(&graph())
            .and_then(|g| g.inputs())
            .unwrap_or_default()
    });
    let controls = number_controls(&inputs());
    let colors = inputs()
        .into_iter()
        .filter_map(|(name, input)| {
            if let InputValue::Color(hex) = input {
                Some((name, hex))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let vectors = inputs()
        .into_iter()
        .filter_map(|(name, input)| {
            if let InputValue::Vector(v) = input {
                Some((name, v))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let gradients = inputs()
        .into_iter()
        .filter_map(|(name, input)| {
            if let InputValue::Gradient(g) = input {
                Some((name, g))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let mut groups = vec![
        "Shape",
        "Light & material",
        "Color & emission",
        "Mist",
        "Finish",
    ]
    .into_iter()
    .map(String::from)
    .collect::<Vec<_>>();
    let mut extra = BTreeSet::new();
    for c in controls.iter().filter(|c| c.axis.is_none()) {
        extra.insert(c.group.clone());
    }
    for (name, _) in &colors {
        extra.insert(input_group(name, "Colors"));
    }
    for (name, _) in &vectors {
        extra.insert(input_group(name, "Vectors"));
    }
    for (name, _) in &gradients {
        extra.insert(input_group(name, "Gradients"));
    }
    extra.retain(|g| !groups.contains(g));
    groups.extend(extra);
    let mut image = use_signal(String::new);
    let mut pinned = use_signal(String::new);
    let mut compare = use_signal(|| false);
    let mut status = use_signal(|| "Choose a sample file to start.".to_string());
    let mut request_id = use_signal(|| 0u64);
    let mut finished_id = use_signal(|| 0u64);
    let mut error = use_signal(String::new);
    let mut note = use_signal(String::new);
    let sender = worker.send.clone();
    use_effect(move || {
        let path = source();
        let controls = values();
        let program = graph();
        if path.is_empty() {
            return;
        }
        let id = *request_id.peek() + 1;
        request_id.set(id);
        error.set(String::new());
        if sender
            .send(Request {
                id,
                source: path,
                graph: program,
                values: controls,
            })
            .is_err()
        {
            error.set("The styling worker stopped. Reopen the styling window.".into());
            finished_id.set(id);
        }
    });
    let receive = worker.receive.clone();
    use_future(move || {
        let receive = receive.clone();
        async move {
            loop {
                let mut replies = Vec::new();
                if let Ok(lock) = receive.lock() {
                    while let Ok(reply) = lock.try_recv() {
                        replies.push(reply);
                    }
                }
                for reply in replies {
                    if reply.id != *request_id.peek() {
                        continue;
                    }
                    finished_id.set(reply.id);
                    match reply.result {
                        Ok((png, text)) => {
                            image.set(format!(
                                "data:image/png;base64,{}",
                                base64::engine::general_purpose::STANDARD.encode(png)
                            ));
                            status.set(text);
                            error.set(String::new());
                        }
                        Err(e) => error.set(e),
                    }
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    });
    let choices = presets();
    let description = choices.get(selected()).map_or_else(
        || "Controls from the open style graph.".into(),
        |p| p.description.clone(),
    );
    let showing = if compare() && !pinned().is_empty() {
        pinned()
    } else {
        image()
    };
    let busy = request_id() != finished_id();
    rsx! {
        style { {include_str!("style_workspace.css")} }
        main { class: "styling",
            header {
                div { class:"brand", span { "FRACTODACTYL" } h1 { "Styling" } }
                div { class:"actions",
                    button { disabled: busy, onclick:move |_| {
                        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|d| d.as_nanos() as u64);
                        source.set(format!("@random:{seed}:{}", preview_width())); compare.set(false);
                    }, "Random place" }
                    button { onclick: move |_| async move {
                        if let Some(file) = rfd::AsyncFileDialog::new().add_filter("Fractal samples", &["fds"]).pick_file().await {
                            source.set(file.path().to_string_lossy().into_owned()); pinned.set(String::new()); compare.set(false);
                        }
                    }, "Open samples…" }
                    button { disabled: image().is_empty() || busy, onclick: move |_| { pinned.set(image()); compare.set(false); note.set("Reference pinned. Adjust controls, then hold Compare.".into()); }, "Pin reference" }
                    button { disabled: pinned().is_empty(), onpointerdown: move |_|compare.set(true), onpointerup: move |_|compare.set(false), onpointerleave: move |_|compare.set(false), onpointercancel:move |_|compare.set(false), onkeydown:move |e| {if e.key()==Key::Enter || e.key()==Key::Character(" ".into()){compare.set(true)}}, onkeyup:move |_|compare.set(false), "Hold to compare" }
                    button { class:"primary", onclick: move |_| async move {
                        let snapshot = export(&graph(), &values());
                        if let Some(file) = rfd::AsyncFileDialog::new().add_filter("Style graph", &["style"]).set_file_name("my-look.style").save_file().await {
                            match std::fs::write(file.path(),snapshot) {
                                Ok(()) => note.set(format!("Saved {}", file.path().display())),
                                Err(e) => error.set(format!("Could not save look: {e}")),
                            }
                        }
                    }, "Save look…" }
                    button { onclick: move |_| async move {
                        if let Some(file) = rfd::AsyncFileDialog::new().add_filter("Style graph", &["style"]).pick_file().await {
                            let loaded = load_look(file.path());
                            match loaded { Ok((text,imported))=>{ baseline.set(text.clone());graph.set(text);values.set(imported);selected.set(usize::MAX);note.set(format!("Opened {}",file.path().display())); }, Err(e)=>error.set(e) }
                        }
                    }, "Open look…" }
                    button { disabled:image().is_empty() || busy, onclick: move |_| async move {
                        let snapshot = image();
                        if let Some(file) = rfd::AsyncFileDialog::new().add_filter("PNG image", &["png"]).set_file_name("my-look.png").save_file().await {
                            let saved = snapshot.split_once(',').ok_or("No image available".to_string())
                                .and_then(|(_,data)|base64::engine::general_purpose::STANDARD.decode(data).map_err(|e|e.to_string()))
                                .and_then(|bytes|std::fs::write(file.path(),bytes).map_err(|e|e.to_string()));
                            match saved { Ok(())=>note.set(format!("Saved {}",file.path().display())),Err(e)=>error.set(e) }
                        }
                    }, "Save PNG…" }
                }
            }
            section { class:"workspace",
                div { class:"stage",
                    div { class:"stage-top",
                        span { if compare() { "Pinned reference" } else if !error().is_empty() { "Last valid preview" } else if busy { "Updating preview…" } else { "Live preview" } }
                        label { class:"preview-quality", "Preview detail"
                            select { aria_label:"Preview detail",value:"{preview_width}",disabled:busy || !source().starts_with("@random:"),onchange:move|e|{
                                if let Ok(width)=e.value().parse::<u32>() {
                                    if [320,640,960].contains(&width) {
                                        preview_width.set(width);
                                        let seed = { let current=source.peek();current.strip_prefix("@random:").map(|s|s.split(':').next().unwrap().to_string()) };
                                        if let Some(seed)=seed {
                                            source.set(format!("@random:{seed}:{width}"));
                                        }
                                    }
                                }
                            },
                                if source().starts_with("@random:") {
                                    option{value:"320","Fast"}option{value:"640","Sharp"}option{value:"960","High detail"}
                                } else {
                                    option{value:"320","Saved resolution"}
                                }
                            }
                        }
                    }
                    div { class:"image-area",
                        if showing.is_empty() {
                            div { class:"empty", h2 { "Give the light something to follow." } p { "Open a .fds sample file, choose a material, and explore its shape and light." } }
                        } else {
                            img { src: showing, alt:"Fractal styled by the current graph settings", draggable:"false" }
                        }
                    }
                    div { class:"status", role:"status", if busy { "Updating preview…" } else { {status().lines().next().unwrap_or_default().to_string()} } }
                    details { class:"diagnostics",summary{"Render details & camera"}div { class:"status", "{status}" } }
                    if !error().is_empty() { div { class:"error", role:"alert", "{error}" } }
                    if !note().is_empty() { div { class:"note", role:"status", "{note}" } }
                    div { class:"source", "{source}" }
                }
                aside {
                    div { class:"preset",
                        label { r#for:"preset", "STARTING POINT" }
                        select { id:"preset", value:"{selected}", onchange: move |e| {
                            if let Ok(index) = e.value().parse::<usize>() {
                                if let Some(p) = presets().get(index) { selected.set(index);baseline.set(preset_graph(p).into());graph.set(preset_graph(p).into());values.set(settings(p));note.set(String::new()); }
                            }
                        },
                            if selected() == usize::MAX { option { value:"{usize::MAX}", disabled:true, "Opened look" } }
                            for (index,preset) in choices.iter().enumerate() { option { value:"{index}", "{preset.name}" } }
                        }
                        p { "{description}" }
                        button { class:"reset", disabled:selected()==usize::MAX, onclick: move |_| {let p=presets()[selected()].clone();baseline.set(preset_graph(&p).into());graph.set(preset_graph(&p).into());values.set(settings(&p));}, "Reset this preset" }
                    }
                    for group in groups {
                      if controls.iter().any(|c|c.axis.is_none() && c.group==group) || colors.iter().any(|(n,_)|input_group(n,"Colors")==group) || vectors.iter().any(|(n,_)|input_group(n,"Vectors")==group) || gradients.iter().any(|(n,_)|input_group(n,"Gradients")==group) {
                        details {open:true,
                            summary {"{group}"}
                            for control in controls.iter().filter(|c|c.axis.is_none() && c.group==group).cloned() {
                                NumberField {key:"param-{control.name}",id:format!("param-{}",control.name),label:control.label.clone(),value:values().get(&control.name).copied().unwrap_or(control.value),reset:control.value,min:control.min,max:control.max,step:control.step,
                                    onchange:move|v|{values.write().insert(control.name.clone(),v);}
                                }
                            }
                            for (name,hex) in colors.iter().filter(|(n,_)|input_group(n,"Colors")==group).cloned() {
                                ColorField {key:"color-{name}",id:format!("color-{name}"),label:name.replace('_'," "),color:hex,
                                    onchange:move|hex|graph.set(replace_literal(&graph(),&name,&format!("color {hex}")))
                                }
                            }
                            for (name,gradient) in gradients.iter().filter(|(n,_)|input_group(n,"Gradients")==group).cloned() {
                                GradientField {key:"gradient-{name}",id:format!("gradient-{name}"),label:name.replace('_'," "),
                                    colors:gradient.stops.iter().map(|s|if s.color.starts_with('#'){s.color.clone()}else{colors.iter().find(|(n,_)|n==&s.color).map_or_else(||"#000000".into(),|(_,hex)|hex.clone())}).collect::<Vec<_>>(),
                                    gradient,
                                    onchange:move|g:fd_shade::style::gradient::Gradient|graph.set(replace_literal(&graph(),&name,&g.definition())),
                                    onerror:move|e:String|error.set(e)
                                }
                            }
                            for (name,xy) in vectors.iter().filter(|(n,_)|input_group(n,"Vectors")==group).cloned() {
                                DirectionField {key:"vector-{name}",id:format!("vector-{name}"),label:name.replace('_'," "),value:xy,
                                    reset:match reset_inputs().get(&name){Some(InputValue::Vector(v))=>*v,_=>xy},
                                    onchange:move|v:[f32;2]|graph.set(replace_literal(&graph(),&name,&format!("vector {} {}",v[0],v[1])))
                                }
                            }
                        }
                      }
                    }
                    p { class:"hint", "Saved looks are ordinary .style graphs and also render with fd style render." }
                }
            }
        }
    }
}

fn check_workspace(source: PathBuf, output: Option<PathBuf>) -> Result<(), String> {
    let out = output.unwrap_or_else(|| std::env::temp_dir().join("fd-style-check"));
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let path = source.to_str().ok_or("sample path must be UTF-8")?;
    let mut controller = Controller::new();
    let before = std::fs::read(&source).map_err(|e| e.to_string())?;
    if let Some((graph, values)) = INITIAL_LOOK.get() {
        let inputs = Graph::parse(graph)?.inputs()?;
        let image = controller.frame(path, graph, values)?.0;
        let saved = export(graph, values);
        let replay = controller.frame(path, &saved, &BTreeMap::new())?.0;
        if image.data != replay.data {
            return Err("saved look changed its appearance".into());
        }
        std::fs::write(out.join("opened-look.png"), fd_shade::png(&image))
            .map_err(|e| e.to_string())?;
        std::fs::write(out.join("opened-look.style"), saved).map_err(|e| e.to_string())?;
        // Exercise the same edits as the controls, then replay the saved graph
        // with fresh uniforms. This catches previews whose edits aren't exported.
        let mut edited_values = values.clone();
        if let Some(control) = number_controls(&inputs).iter().find(|c| c.axis.is_none()) {
            let next = if control.value > (control.min + control.max) * 0.5 {
                control.min
            } else {
                control.max
            };
            edited_values.insert(control.name.clone(), next);
        }
        let mut edited = graph.clone();
        if let Some((name, InputValue::Color(hex))) = inputs
            .iter()
            .find(|(_, v)| matches!(v, InputValue::Color(h) if h != "#000000"))
        {
            let rgb = u32::from_str_radix(&hex[1..], 16).map_err(|e| e.to_string())?;
            edited = replace_literal(&edited, name, &format!("color #{:06x}", rgb ^ 0xffffff));
        }
        if let Some((name, InputValue::Vector(xy))) = inputs
            .iter()
            .find(|(_, v)| matches!(v, InputValue::Vector(_)))
        {
            edited = edit_vector(&edited, name, 0, xy[0] + 0.25)?;
        }
        let preview = controller.frame(path, &edited, &edited_values)?.0;
        let edited = export(&edited, &edited_values);
        let replay = Controller::new().frame(path, &edited, &BTreeMap::new())?.0;
        if preview.data != replay.data {
            return Err("edited look changed its appearance when saved".into());
        }
        std::fs::write(out.join("edited-look.style"), edited).map_err(|e| e.to_string())?;
        std::fs::write(out.join("edited-look.png"), fd_shade::png(&preview))
            .map_err(|e| e.to_string())?;
        if std::fs::read(&source).map_err(|e| e.to_string())? != before {
            return Err("styling changed samples".into());
        }
        println!(
            "style_initial_look controls {} saved_replay_equal true unchanged_input true",
            inputs.len()
        );
        return Ok(());
    }
    let mut reader = fd_samples::Reader::open(&source).map_err(|e| e.to_string())?;
    let classes = reader
        .read(fd_samples::ColumnSet::of(&[fd_samples::Column::Class]))
        .map_err(|e| e.to_string())?;
    let (width, height) = reader.header.pixels();
    let ss = reader.header.ss as usize;
    let nx = reader.header.nx as usize;
    let black_pixels: Vec<usize> = (0..width * height)
        .filter(|&i| {
            let x = i % width;
            let y = i / width;
            // Tent support reaches into neighbouring pixels. Only assert black
            // when every covered source sample is non-escaping.
            let min_x = (x * ss).saturating_sub(ss);
            let max_x = ((x + 2) * ss).min(nx);
            let min_y = (y * ss).saturating_sub(ss);
            let max_y = ((y + 2) * ss).min(reader.header.ny as usize);
            (min_y..max_y).all(|sy| (min_x..max_x).all(|sx| !classes.class[sy * nx + sx].escaped()))
        })
        .collect();
    let mut images = Vec::new();
    for (index, p) in presets().iter().enumerate() {
        let values = settings(p);
        let preset_graph = preset_graph(p);
        let (image, stats) = controller.frame(path, preset_graph, &values)?;
        if black_pixels
            .iter()
            .any(|&i| image.data[i * 3..i * 3 + 3] != [0, 0, 0])
        {
            return Err("transport illuminated a fully masked pixel".into());
        }
        let png = fd_shade::png(&image);
        if images.contains(&png) {
            return Err(format!("preset {} duplicates a previous image", p.name));
        }
        let replay = controller.frame(path, preset_graph, &values)?.0;
        if png != fd_shade::png(&replay) {
            return Err("preset replay changed pixels".into());
        }
        std::fs::write(out.join(format!("preset-{index}.png")), &png).map_err(|e| e.to_string())?;
        let saved = export(preset_graph, &values);
        let compiled = Graph::parse(&saved)?.compile()?;
        if compiled.parameters.into_iter().collect::<BTreeMap<_, _>>() != values {
            return Err("saved look changed parameters".into());
        }
        std::fs::write(out.join(format!("preset-{index}.style")), saved)
            .map_err(|e| e.to_string())?;
        println!(
            "style_preset {index} {:?} {stats} replay_equal true",
            p.name
        );
        images.push(png);
    }
    let base = defaults();
    let reference = fd_shade::png(&controller.frame(path, GRAPH, &base)?.0);
    let stats = &controller.renderer.as_ref().unwrap().stats;
    let resources = (stats.allocations, stats.pipelines, stats.sample_uploads);
    for control in CONTROLS {
        let mut values = base.clone();
        let current = values[control.name];
        // Avoid testing a periodic control at equivalent endpoints (phase 0
        // and 1 are the same look). Use a substantial interior change instead.
        let fraction = (current - control.min) / (control.max - control.min);
        values.insert(
            control.name.into(),
            control.min + (control.max - control.min) * if fraction < 0.5 { 0.73 } else { 0.27 },
        );
        let image = controller.frame(path, GRAPH, &values)?.0;
        if fd_shade::png(&image) == reference {
            return Err(format!("slider {} has no visible effect", control.name));
        }
        let stats = &controller.renderer.as_ref().unwrap().stats;
        if (stats.allocations, stats.pipelines, stats.sample_uploads) != resources {
            return Err("slider change rebuilt GPU resources".into());
        }
        println!(
            "style_control {} visible_change true resource_reuse true",
            control.name
        );
    }
    // Opening a saved look must preserve its graph, not silently substitute the
    // current bundled material. This also keeps earlier workspace exports usable.
    let custom = GRAPH.replace("cyan = color #139eea", "cyan = color #ff2020");
    let custom_image = fd_shade::png(&controller.frame(path, &custom, &base)?.0);
    if custom_image == reference {
        return Err("imported graph was ignored".into());
    }
    let reopened = export(&custom, &base);
    if fd_shade::png(&controller.frame(path, &reopened, &base)?.0) != custom_image {
        return Err("saved graph changed its appearance when reopened".into());
    }
    println!("style_saved_graph appearance_replay true");
    if std::fs::read(&source).map_err(|e| e.to_string())? != before {
        return Err("styling changed samples".into());
    }
    println!("style_workspace_check presets {} controls {} sample_uploads {} protected_black_pixels {} unchanged_input true output {}",presets().len(),CONTROLS.len(),resources.2,black_pixels.len(),out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_direction_and_stop_drags_reuse_gpu_resources_and_match_saved_look() {
        let source = include_str!("../../../tools/research/looks/probes/feather-ember.style");
        // Read moving sample data to exercise gradient rate propagation too.
        let source = source.replace("stripe = source stripe", "stripe = source de");
        let samples = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../fd-shade/src/gpu/frozen/fixture.fds"
        );
        let mut controller = Controller::new();
        controller
            .frame(samples, &source, &BTreeMap::new())
            .unwrap();
        let initial = controller.renderer.as_ref().unwrap().stats.clone();
        let started = std::time::Instant::now();
        for i in 0..20 {
            let changed = source
                .replace("#b8321a", &format!("#{:06x}", 0x102030 + i * 100))
                .replace("vector -0.6 0.8", &format!("vector {} 0.8", i as f32 / 20.))
                .replace("0.5 c1", &format!("{} #123456", 0.3 + i as f32 / 100.));
            let image = controller
                .frame(samples, &changed, &BTreeMap::new())
                .unwrap()
                .0;
            let stats = &controller.renderer.as_ref().unwrap().stats;
            assert_eq!(
                stats.frames,
                initial.frames + i as u64 + 1,
                "renderer rebuilt during a drag"
            );
            assert_eq!(stats.allocations, initial.allocations);
            assert_eq!(stats.sample_uploads, initial.sample_uploads);
            if i == 19 {
                let mut reader = fd_samples::Reader::open(std::path::Path::new(samples)).unwrap();
                let compiled = Graph::parse(&changed).unwrap().compile().unwrap();
                let data = reader.read(columns(&compiled)).unwrap();
                let mut saved = StyleRenderer::new(compiled, &reader.header, &data).unwrap();
                saved.set_reconstruction(1., [0.5, 0.5]).unwrap();
                let replay = saved.frame(0., true).unwrap();
                assert_eq!(fd_shade::png(&image), fd_shade::png(&replay));
            }
        }
        eprintln!(
            "20 palette/direction/stop edits: {:?}; one renderer/sample upload",
            started.elapsed()
        );
    }

    #[test]
    fn generated_place_reuses_samples_until_a_look_needs_more_columns() {
        let fire = include_str!("../../../tools/research/looks/probes/fire.style");
        let metal = include_str!("../../../tools/research/looks/probes/metallic.style");
        let mut controller = Controller::new();
        controller
            .frame("@random:42", fire, &BTreeMap::new())
            .unwrap();
        let place = controller.generated.as_ref().unwrap().header.view.clone();
        assert!(controller
            .generated
            .as_ref()
            .unwrap()
            .samples
            .stripe
            .is_none());
        controller
            .frame("@random:42", metal, &BTreeMap::new())
            .unwrap();
        let preview = controller.generated.as_ref().unwrap();
        assert_eq!(preview.header.view, place);
        assert!(preview.samples.stripe.is_some());
        let seconds = preview.seconds;
        controller
            .frame(
                "@random:42",
                &metal.replace("#d8dde4", "#ff6600"),
                &BTreeMap::new(),
            )
            .unwrap();
        assert_eq!(controller.generated.as_ref().unwrap().seconds, seconds);
        assert_eq!(controller.generated.as_ref().unwrap().header.view, place);
        controller
            .frame("@random:42:640", fire, &BTreeMap::new())
            .unwrap();
        let sharper = controller.generated.as_ref().unwrap();
        assert_eq!(sharper.header.pixels(), (640, 360));
        assert_eq!(
            sharper.header.view, place,
            "detail changes must keep the camera"
        );
    }

    #[test]
    fn graph_controls_and_saved_edits_preserve_arbitrary_looks() {
        // These real graphs used to be rejected by the workbench-only gate.
        for (source, parameter, color, vector) in [
            (
                include_str!("../../../tools/research/looks/probes/fire.style"),
                "ls",
                "red",
                "sun",
            ),
            (
                include_str!("../../../tools/research/looks/probes/metallic.style"),
                "lo",
                "silver",
                "sun",
            ),
        ] {
            let graph = Graph::parse(source).unwrap();
            let inputs = graph.inputs().unwrap();
            let controls = number_controls(&inputs);
            let parameter_names: BTreeSet<_> = inputs
                .iter()
                .filter_map(|(name, v)| {
                    matches!(v, InputValue::Parameter { .. }).then_some(name.clone())
                })
                .collect();
            assert_eq!(
                controls
                    .iter()
                    .filter(|c| c.axis.is_none())
                    .map(|c| c.name.clone())
                    .collect::<BTreeSet<_>>(),
                parameter_names
            );
            assert_eq!(controls.iter().filter(|c| c.name == vector).count(), 2);
            let changed = edit_vector(source, vector, 1, -0.25).unwrap();
            let changed = replace_literal(&changed, color, "color #123456");
            let saved = export(&changed, &BTreeMap::from([(parameter.into(), 0.4)]));
            let reopened = Graph::parse(&saved).unwrap();
            reopened.compile().unwrap();
            let edited = reopened
                .inputs()
                .unwrap()
                .into_iter()
                .collect::<BTreeMap<_, _>>();
            assert_eq!(edited[color], InputValue::Color("#123456".into()));
            assert!(matches!(
                edited[parameter],
                InputValue::Parameter { value: 0.4, .. }
            ));
            assert!(matches!(edited[vector], InputValue::Vector([_, -0.25])));
            for (name, value) in inputs {
                if name != parameter && name != color && name != vector {
                    assert_eq!(edited[&name], value, "unrelated input {name}");
                }
            }
        }
        // Whitespace and range annotations must survive parameter export.
        let graph = "version 1\nsurface c\nemission c\nc = color #ffffff\n  signed\t=\tparam -0.5 range -2 2\n";
        let saved = export(graph, &BTreeMap::from([("signed".into(), -1.)]));
        let inputs = Graph::parse(&saved).unwrap().inputs().unwrap();
        assert!(inputs.contains(&(
            "signed".into(),
            InputValue::Parameter {
                value: -1.,
                range: Some([-2., 2.])
            }
        )));
        let control = number_controls(&inputs)
            .into_iter()
            .find(|c| c.name == "signed")
            .unwrap();
        assert_eq!([control.min, control.max], [-2., 2.]);
    }
}
