//! Gradient definition shared by graph compilation and authoring controls.
use super::{Compiler, Graph, ValueType, STYLE_TAPS};

#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    pub position: f32,
    pub color: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    pub input: String,
    pub wrap: bool,
    pub stops: Vec<Stop>,
}

pub fn linear_color(hex: &str) -> Result<[f32; 3], String> {
    let rgb = hex
        .strip_prefix('#')
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .ok_or("gradient color must be #rrggbb")?;
    Ok(crate::studio::linear(rgb))
}
impl Graph {
    /// Resolve a literal or named color constant for an authoring control.
    pub fn color_literal(&self, color: &str) -> Result<String, String> {
        let literal = if color.starts_with('#') {
            color.to_string()
        } else {
            let node = self
                .nodes
                .get(color)
                .ok_or_else(|| format!("missing gradient color {color}"))?;
            if node.op != "color" || node.args.len() != 1 {
                return Err(format!("gradient stop {color} must name a color literal"));
            }
            node.args[0].clone()
        };
        linear_color(&literal)?;
        Ok(literal)
    }
}
impl Gradient {
    pub(super) fn parse(graph: &Graph, args: &[String]) -> Result<Self, String> {
        if args.len() < 6 || args.len() > 34 || !args.len().is_multiple_of(2) {
            return Err("gradient expects X wrap|clamp and 2..16 position/color stops".into());
        }
        let wrap = match args[1].as_str() {
            "wrap" => true,
            "clamp" => false,
            _ => return Err("gradient mode must be wrap or clamp".into()),
        };
        let mut stops = Vec::new();
        for pair in args[2..].chunks_exact(2) {
            let position = pair[0]
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && (0.0..=1.).contains(v))
                .ok_or("gradient stop positions must be in 0..1")?;
            if stops.last().is_some_and(|s: &Stop| {
                s.position >= position || position - s.position < f32::MIN_POSITIVE
            }) {
                return Err("gradient stop positions must be strictly increasing".into());
            }
            graph.color_literal(&pair[1])?;
            stops.push(Stop {
                position,
                color: pair[1].clone(),
            });
        }
        Ok(Self {
            input: args[0].clone(),
            wrap,
            stops,
        })
    }
    pub fn definition(&self) -> String {
        format!(
            "gradient {} {} {}",
            self.input,
            if self.wrap { "wrap" } else { "clamp" },
            self.stops
                .iter()
                .map(|s| format!("{} {}", s.position, s.color))
                .collect::<Vec<_>>()
                .join(" ")
        )
    }
}
impl Compiler<'_> {
    pub(super) fn gradient(
        &mut self,
        args: &[String],
    ) -> Result<(ValueType, String, String), String> {
        let gradient = Gradient::parse(self.graph, args)?;
        let (x, kind) = self.visit(&gradient.input)?;
        if kind != ValueType::Scalar {
            return Err("gradient input must be scalar".into());
        }
        let rx = self.rate(&x);
        let (coordinate, rate) = if gradient.wrap {
            if rx != "0.0" {
                self.result.taps = STYLE_TAPS;
                self.result.sources.insert("de".into());
                let response = format!("band_response({rx})");
                (
                    format!("fract({x}+style_j*(1.0-{response}))"),
                    format!("({rx})*{response}"),
                )
            } else {
                (format!("fract({x})"), rx.clone())
            }
        } else {
            (x, rx)
        };
        let mut colors = Vec::new();
        let mut literal = Vec::new();
        let mut positions = Vec::new();
        for stop in &gradient.stops {
            let rgb = linear_color(&self.graph.color_literal(&stop.color)?)?;
            literal.push(rgb);
            if self.editing {
                let knob = self.literal([rgb[0], rgb[1], rgb[2], stop.position])?;
                colors.push(format!("{knob}.xyz"));
                positions.push(format!("{knob}.w"));
            } else if stop.color.starts_with('#') {
                colors.push(format!("vec3<f32>({:?},{:?},{:?})", rgb[0], rgb[1], rgb[2]));
            } else {
                colors.push(self.visit(&stop.color)?.0);
            }
        }
        let mut expr = colors.last().unwrap().clone();
        let mut slope = 0f32;
        let mut editable_slope = String::from("0.0");
        for i in (0..gradient.stops.len() - 1).rev() {
            if self.editing {
                let (a, b) = (&positions[i], &positions[i + 1]);
                let distance = format!("({b}-{a})");
                let mix = format!(
                    "mix({}, {}, clamp((({coordinate})-{a})/{distance},0.0,1.0))",
                    colors[i],
                    colors[i + 1]
                );
                expr = format!("select({expr},{mix},({coordinate})<={b})");
                let delta = format!("(abs({}-{})/{distance})", colors[i + 1], colors[i]);
                editable_slope = format!(
                    "max({editable_slope}, {})",
                    super::magnitude(&delta, ValueType::Color)
                );
                continue;
            }
            let a = gradient.stops[i].position;
            let b = gradient.stops[i + 1].position;
            let mix = format!(
                "mix({}, {}, clamp((({coordinate})-{:?})/{:?},0.0,1.0))",
                colors[i],
                colors[i + 1],
                a,
                b - a
            );
            expr = format!("select({expr},{mix},({coordinate})<={b:?})");
            for channel in 0..3 {
                slope = slope.max((literal[i + 1][channel] - literal[i][channel]).abs() / (b - a));
            }
        }
        Ok((
            ValueType::Color,
            expr,
            if rate == "0.0" {
                "0.0".into()
            } else if self.editing {
                format!("({rate})*({editable_slope})")
            } else {
                format!("({rate})*{slope:?}")
            },
        ))
    }
}
