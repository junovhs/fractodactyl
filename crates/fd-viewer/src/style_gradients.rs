//! Authoring operations over the same gradient definition the WGSL compiler reads.
use crate::style_widgets::{hex, ColorField, NumberField};
use dioxus::prelude::*;
use fd_shade::style::gradient::{linear_color, Gradient, Stop};
const WIDTH: f64 = 240.;
const GAP: f32 = 0.0001;

fn sample_hex(gradient: &Gradient, colors: &[String], t: f32) -> Result<String, String> {
    if colors.len() != gradient.stops.len() {
        return Err("gradient colors are incomplete".into());
    }
    let mut value = linear_color(colors.last().ok_or("gradient is empty")?)?;
    for (i, pair) in gradient.stops.windows(2).enumerate() {
        if t <= pair[1].position {
            let a = linear_color(&colors[i])?;
            let b = linear_color(&colors[i + 1])?;
            let u = ((t - pair[0].position) / (pair[1].position - pair[0].position)).clamp(0., 1.);
            value = std::array::from_fn(|c| a[c] + (b[c] - a[c]) * u);
            break;
        }
    }
    Ok(hex(value.map(|x| {
        let v = if x <= 0.0031308 {
            12.92 * x
        } else {
            1.055 * x.powf(1. / 2.4) - 0.055
        };
        (v.clamp(0., 1.) * 255.).round() as u8
    })))
}
pub fn insert(g: &Gradient, colors: &[String], position: f32) -> Result<Gradient, String> {
    if g.stops.len() >= 16 {
        return Err("A gradient has at most 16 stops.".into());
    }
    if !position.is_finite() {
        return Err("Stop position must be finite.".into());
    }
    let position = position.clamp(0., 1.);
    if g.stops.iter().any(|s| (s.position - position).abs() < GAP) {
        return Err("Click between existing stops.".into());
    }
    let color = sample_hex(g, colors, position)?;
    let mut edited = g.clone();
    let i = edited.stops.partition_point(|s| s.position < position);
    edited.stops.insert(i, Stop { position, color });
    Ok(edited)
}
pub fn move_stop(g: &Gradient, index: usize, position: f32) -> Result<Gradient, String> {
    if index >= g.stops.len() || !position.is_finite() {
        return Err("Invalid stop position.".into());
    }
    let left = if index == 0 {
        0.
    } else {
        g.stops[index - 1].position
    };
    let right = g.stops.get(index + 1).map_or(1., |s| s.position);
    let gap = GAP.min((right - left) / 4.);
    let min = if index == 0 { 0. } else { left + gap };
    let max = if index + 1 == g.stops.len() {
        1.
    } else {
        right - gap
    };
    if min > max {
        return Err("Gradient stops are too close to move.".into());
    }
    let mut edited = g.clone();
    edited.stops[index].position = position.clamp(min, max);
    Ok(edited)
}
pub fn remove(g: &Gradient, index: usize) -> Result<Gradient, String> {
    if g.stops.len() <= 2 {
        return Err("Keep at least two gradient stops.".into());
    }
    if index >= g.stops.len() {
        return Err("Invalid gradient stop.".into());
    }
    let mut edited = g.clone();
    edited.stops.remove(index);
    Ok(edited)
}

#[derive(Clone, Copy)]
struct Drag {
    index: usize,
    x: f64,
    top: f64,
    position: f32,
    moved: bool,
    off: bool,
}
#[component]
pub fn GradientField(
    id: String,
    label: String,
    gradient: Gradient,
    colors: Vec<String>,
    onchange: EventHandler<Gradient>,
    onerror: EventHandler<String>,
) -> Element {
    let mut selected = use_signal(|| 0usize);
    let mut drag = use_signal(|| None::<Drag>);
    let mut color_generation = use_signal(|| 0u64);
    let mut open_color = use_signal(|| false);
    let chosen = selected().min(gradient.stops.len() - 1);
    let background = format!(
        "linear-gradient(to right,{})",
        (0..=64)
            .map(|i| {
                let t = i as f32 / 64.;
                format!(
                    "{} {}%",
                    sample_hex(&gradient, &colors, t).unwrap_or_else(|_| "#000000".into()),
                    t * 100.
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    );
    let add_graph = gradient.clone();
    let add_colors = colors.clone();
    let position_graph = gradient.clone();
    let remove_graph = gradient.clone();
    let color_graph = gradient.clone();
    let drag_graph = gradient.clone();
    let finish_graph = gradient.clone();
    rsx! {
        div{class:"gradient-field",
            p{class:"gradient-label","{label}"}
            div{class:"gradient-bar",style:"background:{background}",title:"Click between stops to add; drag a stop off the bar to remove",
                onpointerdown:move|e|{e.prevent_default();let position=(e.element_coordinates().x/WIDTH) as f32;match insert(&add_graph,&add_colors,position){Ok(g)=>{let index=g.stops.iter().position(|s|(s.position-position).abs()<GAP/2.).unwrap_or(0);selected.set(index);open_color.set(false);onchange.call(g);},Err(e)=>onerror.call(e)}},
                for (index,stop) in gradient.stops.clone().into_iter().enumerate(){
                    button{key:"{index}",class:if index==chosen{"gradient-stop selected"}else{"gradient-stop"},aria_label:format!("{} stop {} at {:.1}%",label,index+1,stop.position*100.),style:format!("left:{}%;background:{}",stop.position*100.,colors[index]),
                        onpointerdown:move|e|{e.stop_propagation();e.prevent_default();let c=e.client_coordinates();let p=e.element_coordinates();selected.set(index);open_color.set(false);drag.set(Some(Drag{index,x:c.x,top:c.y-p.y-24.,position:stop.position,moved:false,off:false}));},
                        onkeydown:{let g=gradient.clone();move|e|{let delta=if e.modifiers().shift(){0.001}else{0.01};let result=match e.key(){Key::ArrowLeft=>move_stop(&g,index,g.stops[index].position-delta),Key::ArrowRight=>move_stop(&g,index,g.stops[index].position+delta),Key::Delete|Key::Backspace=>remove(&g,index),Key::Enter=>{e.prevent_default();selected.set(index);open_color.set(true);color_generation+=1;return},Key::Character(k) if k==" "=>{e.prevent_default();selected.set(index);open_color.set(true);color_generation+=1;return},_=>return};e.prevent_default();match result{Ok(g)=>onchange.call(g),Err(e)=>onerror.call(e)}}}
                    }
                }
            }
            div{class:"gradient-stop-settings",
                NumberField{id:format!("{id}-position"),label:"Position",value:gradient.stops[chosen].position,reset:gradient.stops[chosen].position,min:0.,max:1.,step:0.001,
                    onchange:move|p|match move_stop(&position_graph,chosen,p){Ok(g)=>onchange.call(g),Err(e)=>onerror.call(e)}
                }
                ColorField{key:"{chosen}-{color_generation}",id:format!("{id}-color"),label:format!("Stop {} color",chosen+1),color:colors[chosen].clone(),start_open:open_color(),
                    onchange:move|hex|{let mut g=color_graph.clone();g.stops[chosen].color=hex;onchange.call(g);}
                }
                button{class:"remove-stop",disabled:gradient.stops.len()<=2,onclick:move|_|match remove(&remove_graph,chosen){Ok(g)=>{selected.set(chosen.min(g.stops.len()-1));onchange.call(g);},Err(e)=>onerror.call(e)},"Remove stop"}
            }
        }
        if let Some(state)=drag(){
            div{class:"drag-capture",onpointermove:move|e|{let p=e.client_coordinates();let dx=p.x-state.x;let mut next=state;next.moved=state.moved||dx.abs()>3.||(p.y-state.top-24.).abs()>20.;next.off=p.y<state.top-30.||p.y>state.top+85.;drag.set(Some(next));if !next.off{match move_stop(&drag_graph,state.index,state.position+(dx/WIDTH) as f32){Ok(g)=>onchange.call(g),Err(e)=>onerror.call(e)}}},
                onpointerup:move|_|{let end=drag().unwrap_or(state);drag.set(None);if end.off{match remove(&finish_graph,end.index){Ok(g)=>{selected.set(end.index.min(g.stops.len()-1));onchange.call(g)},Err(e)=>onerror.call(e)}}else if !end.moved{open_color.set(true);color_generation+=1;}},
                onpointerleave:move|_|drag.set(None),onpointercancel:move|_|drag.set(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stop_edits_sample_linear_light_and_save_a_valid_graph() {
        let source="version 1\nsurface col\nemission black\nx = param 0.5\nblack = color #000000\nwhite = color #ffffff\ncol = gradient x clamp 0 black 1 white\n";
        let graph = fd_shade::style::Graph::parse(source).unwrap();
        let gradient = graph
            .inputs()
            .unwrap()
            .into_iter()
            .find_map(|(_, v)| {
                if let fd_shade::style::InputValue::Gradient(g) = v {
                    Some(g)
                } else {
                    None
                }
            })
            .unwrap();
        let edited = insert(&gradient, &["#000000".into(), "#ffffff".into()], 0.5).unwrap();
        assert_eq!(
            edited.stops[1].color, "#bcbcbc",
            "half of linear white is not sRGB #808080"
        );
        let moved = move_stop(&edited, 1, 0.7).unwrap();
        assert_eq!(moved.stops[1].position, 0.7);
        let crossed = move_stop(&moved, 1, 2.).unwrap();
        assert!(crossed.stops[1].position < crossed.stops[2].position);
        let saved = source.replace("gradient x clamp 0 black 1 white", &moved.definition());
        fd_shade::style::Graph::parse(&saved)
            .unwrap()
            .compile()
            .unwrap();
        assert!(saved.contains("0.7 #bcbcbc"));
        let removed = remove(&moved, 1).unwrap();
        assert_eq!(removed, gradient);
        assert!(remove(&removed, 0).is_err());
        assert!(insert(&gradient, &["#000000".into(), "#ffffff".into()], 0.).is_err());
    }
}
