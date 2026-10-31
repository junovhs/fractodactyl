//! Native Dioxus look controls. Value transforms are independent of UI events.
use dioxus::prelude::*;

#[derive(Clone, Copy)]
pub struct ColorHistory(pub Signal<Vec<String>>);

pub fn scrub(start: f32, delta: f64, min: f32, max: f32, shift: bool, ctrl: bool) -> f32 {
    let factor = if shift { 0.1 } else { 1. } * if ctrl { 10. } else { 1. };
    (f64::from(start) + delta * (f64::from(max) - f64::from(min)) / 200. * factor)
        .clamp(f64::from(min), f64::from(max)) as f32
}
pub fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let rgb = u32::from_str_radix(h, 16).ok()?;
    Some([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
}
pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}
pub fn rgb_hsv(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|x| f32::from(x) / 255.);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0. {
        0.
    } else if max == r {
        60. * ((g - b) / d).rem_euclid(6.)
    } else if max == g {
        60. * ((b - r) / d + 2.)
    } else {
        60. * ((r - g) / d + 4.)
    };
    [h, if max == 0. { 0. } else { d / max }, max]
}
pub fn hsv_rgb([h, s, v]: [f32; 3]) -> [u8; 3] {
    let (h, s, v) = (h.rem_euclid(360.) / 60., s.clamp(0., 1.), v.clamp(0., 1.));
    let c = v * s;
    let x = c * (1. - (h % 2. - 1.).abs());
    let m = v - c;
    let rgb = match h as u32 {
        0 => [c, x, 0.],
        1 => [x, c, 0.],
        2 => [0., c, x],
        3 => [0., x, c],
        4 => [x, 0., c],
        _ => [c, 0., x],
    };
    rgb.map(|a| ((a + m) * 255.).round().clamp(0., 255.) as u8)
}
pub fn vector(angle: f32, length: f32) -> [f32; 2] {
    [angle.cos() * length, angle.sin() * length]
}
pub fn polar(v: [f32; 2]) -> [f32; 2] {
    [v[1].atan2(v[0]), v[0].hypot(v[1])]
}
pub fn dial(x: f64, y: f64, size: f64, length: f32) -> [f32; 2] {
    vector((y - size / 2.).atan2(x - size / 2.) as f32, length)
}

#[component]
pub fn NumberField(
    id: String,
    label: String,
    value: f32,
    reset: f32,
    min: f32,
    max: f32,
    step: f32,
    onchange: EventHandler<f32>,
) -> Element {
    let mut drag = use_signal(|| None::<(f64, f32)>);
    let mut tapped = use_signal(|| None::<std::time::Instant>);
    let percent = ((value - min) / (max - min)).clamp(0., 1.) * 100.;
    let name = label.clone();
    let step_text = format!("{step:.6}");
    let precision = step_text
        .trim_end_matches('0')
        .split_once('.')
        .map_or(0, |(_, decimals)| decimals.len());
    let display = format!("{value:.precision$}");
    rsx! {
        div{class:"number-field",
            button{class:"scrub-label",aria_controls:id.clone(),title:"Drag to scrub · Shift finer · Ctrl coarser · double-click to reset",
                onpointerdown:move|e|{e.prevent_default();let now=std::time::Instant::now();if tapped().is_some_and(|t|now.duration_since(t).as_millis()<350){onchange.call(reset);tapped.set(None);}else{tapped.set(Some(now));drag.set(Some((e.client_coordinates().x,value)));}},
                ondoubleclick:move|_|onchange.call(reset),
                onkeydown:move|e|{let sign=match e.key(){Key::ArrowRight|Key::ArrowUp=>1.,Key::ArrowLeft|Key::ArrowDown=>-1.,Key::Home=>{onchange.call(reset);return},_=>return};e.prevent_default();onchange.call((value+sign*step).clamp(min,max));},
                "{label}"
            }
            input{id,r#type:"number",aria_label:name,min:"{min}",max:"{max}",step:"{step}",value:display,oninput:move|e|{if let Ok(v)=e.value().parse::<f32>(){if v.is_finite(){onchange.call(v.clamp(min,max));}}}}
            span{class:"number-fill",style:"width:{percent}%"}
        }
        if let Some((start,base))=drag(){
            div{class:"drag-capture scrub-capture",onpointermove:move|e|{let dx=e.client_coordinates().x-start;if dx.abs()>3.{tapped.set(None);}onchange.call(scrub(base,dx,min,max,e.modifiers().shift(),e.modifiers().ctrl()));},onpointerup:move|_|drag.set(None),onpointerleave:move|_|drag.set(None),onpointercancel:move|_|drag.set(None)}
        }
    }
}

#[component]
pub fn ColorField(
    id: String,
    label: String,
    color: String,
    onchange: EventHandler<String>,
    #[props(default = false)] start_open: bool,
) -> Element {
    let mut open = use_signal(|| start_open);
    let mut drag = use_signal(|| None::<[f64; 2]>);
    let mut latent_hue = use_signal(|| 0f32);
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let local_recent = use_signal(Vec::<String>::new);
    let mut recent = try_use_context::<ColorHistory>().map_or(local_recent, |history| history.0);
    let mut hsv = rgb_hsv(parse_hex(&color).unwrap_or([0; 3]));
    if hsv[1] == 0. {
        hsv[0] = latent_hue();
    }
    let hue = hsv[0];
    let saturation = hsv[1] * 100.;
    let value = (1. - hsv[2]) * 100.;
    let focus_color = color.clone();
    let toggle_color = color.clone();
    let escape_color = color.clone();
    let close_color = color.clone();
    let square_id = format!("{id}-sv");
    rsx! {
        div{class:"color-field",
            label{r#for:id.clone(),"{label}"}
            button{id, class:"color-swatch",style:"background:{color}",aria_label:format!("Choose {label}"),aria_expanded:"{open}",onclick:move|_|{if open(){let mut r=recent.write();if !r.contains(&toggle_color){r.insert(0,toggle_color.clone());r.truncate(8);}}open.toggle();}}
            span{class:"hex-value","{color}"}
            if open(){
                div{class:"picker-backdrop",onclick:move|_|{let mut r=recent.write();if !r.contains(&close_color){r.insert(0,close_color.clone());r.truncate(8);}open.set(false);}}
                div{class:"color-popover",role:"group",aria_label:format!("{label} color picker"),onkeydown:move|e|{if e.key()==Key::Escape{let mut r=recent.write();if !r.contains(&escape_color){r.insert(0,escape_color.clone());r.truncate(8);}open.set(false);}},
                    div{id:square_id, class:"sv-square",tabindex:0,role:"slider",aria_label:"Saturation and value; arrow keys adjust",aria_valuemin:"0",aria_valuemax:"100",aria_valuetext:format!("saturation {:.0}%, value {:.0}%",hsv[1]*100.,hsv[2]*100.),
                        style:"background:linear-gradient(to top,#000,transparent),linear-gradient(to right,#fff,transparent),hsl({hue},100%,50%)",
                        onpointerdown:move|e|{e.prevent_default();let c=e.client_coordinates();let p=e.element_coordinates();drag.set(Some([c.x-p.x,c.y-p.y]));onchange.call(hex(hsv_rgb([hue,(p.x/200.).clamp(0.,1.) as f32,(1.-p.y/150.).clamp(0.,1.) as f32])));},
                        onkeydown:move|e|{let mut next=hsv;let step=if e.modifiers().shift(){0.001}else{0.01};match e.key(){Key::ArrowLeft=>next[1]-=step,Key::ArrowRight=>next[1]+=step,Key::ArrowUp=>next[2]+=step,Key::ArrowDown=>next[2]-=step,_=>return}e.prevent_default();onchange.call(hex(hsv_rgb(next)));},
                        span{class:"sv-cursor",style:"left:{saturation}%;top:{value}%"}
                    }
                    input{class:"hue-strip",r#type:"range",aria_label:"Hue",min:"0",max:"360",step:"0.1",value:"{hue}",oninput:move|e|{if let Ok(h)=e.value().parse::<f32>(){latent_hue.set(h);onchange.call(hex(hsv_rgb([h,hsv[1],hsv[2]])));}}}
                    input{class:"hex-input",r#type:"text",aria_label:"Hex color",value:if editing(){draft()}else{color.clone()},aria_invalid:"{editing() && parse_hex(&draft()).is_none()}",
                        onfocus:move|_|{draft.set(focus_color.clone());editing.set(true);},
                        oninput:move|e|{let text=e.value();draft.set(text.clone());if let Some(rgb)=parse_hex(&text){onchange.call(hex(rgb));}},onblur:move|_|editing.set(false)
                    }
                    div{class:"recent-colors",aria_label:"Recent colors",
                        for c in recent(){button{class:"recent-swatch",style:"background:{c}",aria_label:format!("Use {c}"),onclick:move|_|onchange.call(c.clone())}}
                    }
                }
            }
        }
        if let Some(origin)=drag(){div{class:"drag-capture",onpointermove:move|e|{let p=e.client_coordinates();onchange.call(hex(hsv_rgb([hue,((p.x-origin[0])/200.).clamp(0.,1.) as f32,(1.-(p.y-origin[1])/150.).clamp(0.,1.) as f32])));},onpointerup:move|_|drag.set(None),onpointerleave:move|_|drag.set(None),onpointercancel:move|_|drag.set(None)}}
    }
}

#[component]
pub fn DirectionField(
    id: String,
    label: String,
    value: [f32; 2],
    reset: [f32; 2],
    onchange: EventHandler<[f32; 2]>,
) -> Element {
    let mut drag = use_signal(|| None::<[f64; 2]>);
    let [angle, length] = polar(value);
    let degrees = angle.to_degrees();
    let x = 32. + 24. * angle.cos();
    let y = 32. + 24. * angle.sin();
    rsx! {
        div{class:"direction-field",
            div{class:"angle-dial",role:"slider",tabindex:0,aria_label:format!("{label} angle"),aria_valuenow:"{degrees}",aria_valuemin:"-180",aria_valuemax:"180",
                onpointerdown:move|e|{e.prevent_default();let c=e.client_coordinates();let p=e.element_coordinates();drag.set(Some([c.x-p.x,c.y-p.y]));onchange.call(dial(p.x,p.y,64.,length));},
                ondoubleclick:move|_|onchange.call(reset),
                onkeydown:move|e|{let sign=match e.key(){Key::ArrowLeft|Key::ArrowDown=>-1.,Key::ArrowRight|Key::ArrowUp=>1.,Key::Home=>{onchange.call(reset);return},_=>return};e.prevent_default();onchange.call(vector(angle+sign*std::f32::consts::PI/180.,length));},
                svg{width:"64",height:"64",view_box:"0 0 64 64",circle{cx:"32",cy:"32",r:"26"}line{x1:"32",y1:"32",x2:"{x}",y2:"{y}"}circle{class:"dial-tip",cx:"{x}",cy:"{y}",r:"3"}}
            }
            div{class:"direction-values",p{"{label} · {degrees:.1}°"}
                NumberField{id:format!("{id}-length"),label:"Length",value:length,reset:polar(reset)[1],min:0.,max:(polar(reset)[1]*4.).max(length*2.).max(1.),step:0.01,onchange:move|n|onchange.call(vector(angle,n))}
            }
        }
        if let Some(origin)=drag(){div{class:"drag-capture",onpointermove:move|e|{let p=e.client_coordinates();onchange.call(dial(p.x-origin[0],p.y-origin[1],64.,length));},onpointerup:move|_|drag.set(None),onpointerleave:move|_|drag.set(None),onpointercancel:move|_|drag.set(None)}}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_fields_deliver_validated_edits_through_dioxus_events() {
        use dioxus::core::Mutation;
        use std::{any::Any, cell::RefCell, rc::Rc};
        #[derive(Props, Clone, PartialEq)]
        struct HarnessProps {
            output: Rc<RefCell<Vec<String>>>,
        }
        fn harness(props: HarnessProps) -> Element {
            let numbers = props.output.clone();
            let colors = props.output;
            rsx! {
                NumberField{id:"number",label:"Gain",value:1.,reset:1.,min:0.,max:2.,step:0.01,onchange:move|v:f32|numbers.borrow_mut().push(v.to_string())}
                ColorField{id:"color",label:"Tint",color:"#ff0000",start_open:true,onchange:move|v:String|colors.borrow_mut().push(v)}
            }
        }
        dioxus::html::set_event_converter(Box::new(dioxus::html::SerializedHtmlEventConverter));
        let output = Rc::new(RefCell::new(Vec::new()));
        let mut dom = VirtualDom::new_with_props(
            harness,
            HarnessProps {
                output: output.clone(),
            },
        );
        let edits = dom.rebuild_to_vec();
        let inputs = edits
            .edits
            .iter()
            .filter_map(|m| {
                if let Mutation::NewEventListener { name, id } = m {
                    (name == "input").then_some(*id)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let send = |id, text: &str| {
            let data = dioxus::html::SerializedFormData::new(text.into(), Vec::new());
            let data = Rc::new(dioxus::html::PlatformEventData::new(Box::new(data))) as Rc<dyn Any>;
            dom.runtime()
                .handle_event("input", Event::new(data, true), id);
        };
        send(inputs[0], "2.75");
        assert_eq!(output.borrow().last().unwrap(), "2");
        let count = output.borrow().len();
        send(inputs[0], "NaN");
        assert_eq!(output.borrow().len(), count);
        send(*inputs.last().unwrap(), "#12abef");
        assert_eq!(output.borrow().last().unwrap(), "#12abef");
        let count = output.borrow().len();
        send(*inputs.last().unwrap(), "#invalid");
        assert_eq!(output.borrow().len(), count);
    }
    #[test]
    fn scrub_respects_ranges_and_precision_modifiers() {
        assert_eq!(scrub(10., 20., 0., 100., false, false), 20.);
        assert_eq!(scrub(10., 20., 0., 100., true, false), 11.);
        assert_eq!(scrub(10., 20., 0., 100., false, true), 100.);
        assert_eq!(scrub(-1., 50., -2., 2., false, false), 0.);
        assert_eq!(scrub(0., -1000., -2., 2., false, false), -2.);
        assert_eq!(scrub(10., 20., 0., 100., true, true), 20.);
    }
    #[test]
    fn hsv_round_trip_preserves_a_thousand_srgb_colors() {
        let mut seed = 47u32;
        for _ in 0..1000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let rgb = [(seed >> 16) as u8, (seed >> 8) as u8, seed as u8];
            let recovered = hsv_rgb(rgb_hsv(rgb));
            for (a, b) in rgb.into_iter().zip(recovered) {
                assert!(a.abs_diff(b) <= 1)
            }
            assert_eq!(parse_hex(&hex(rgb)), Some(rgb));
        }
        for rgb in [
            [0, 0, 0],
            [255, 255, 255],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
        ] {
            assert_eq!(hsv_rgb(rgb_hsv(rgb)), rgb);
        }
        assert!(parse_hex("#ff00").is_none());
        assert!(parse_hex("#qq0011").is_none());
    }
    #[test]
    fn direction_dial_preserves_angle_and_length() {
        for i in 0..1000 {
            let angle = i as f32 / 1000. * std::f32::consts::TAU - std::f32::consts::PI;
            let length = 0.1 + (i % 19) as f32 / 10.;
            let v = vector(angle, length);
            let [got, n] = polar(v);
            let angular_error = (got - angle + std::f32::consts::PI)
                .rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            assert!(angular_error.abs() < 1e-6);
            assert!((n - length).abs() < 1e-6);
            let d = dial(
                f64::from(32. + 20. * angle.cos()),
                f64::from(32. + 20. * angle.sin()),
                64.,
                length,
            );
            assert!((d[0] - v[0]).abs() < 1e-6 && (d[1] - v[1]).abs() < 1e-6);
        }
        assert_eq!(polar([0., 0.]), [0., 0.]);
    }
}
