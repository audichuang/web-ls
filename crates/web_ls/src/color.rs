//! The colors written in stylesheets, for clients to show and pick.

use tsrs_lsproto::{self as lsproto, Json, Value};
use web_syntax::Span;
use web_syntax::css::NodeKind;

use crate::Workspace;
use crate::document::Document;
use crate::tailwind::{lists, value};

/// Red, green, blue and alpha, from 0 to 1.
pub type Rgba = [f64; 4];

/// The named colors of CSS with their hexadecimal values.
pub const NAMED: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc \
bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 \
cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c \
cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 \
darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 \
darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise \
00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick \
b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod \
daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo \
4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue \
add8e6 lightcoral f08080 lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey \
d3d3d3 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 \
lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta \
ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen \
3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue \
191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 \
olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise \
afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 \
purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 \
sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd \
slategray 708090 slategrey 708090 snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle \
d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 \
yellowgreen 9acd32";

fn hex(digits: &str) -> Option<Rgba> {
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize, length: usize| {
        let value = u32::from_str_radix(&digits[i * length..(i + 1) * length], 16).ok()?;
        Some(f64::from(value) / if length == 1 { 15.0 } else { 255.0 })
    };
    let (count, length) = match digits.len() {
        3 => (3, 1),
        4 => (4, 1),
        6 => (3, 2),
        8 => (4, 2),
        _ => return None,
    };
    let alpha = if count == 4 { digit(3, length)? } else { 1.0 };
    Some([digit(0, length)?, digit(1, length)?, digit(2, length)?, alpha])
}

/// The products of a matrix with a vector.
fn transform(matrix: [[f64; 3]; 3], [x, y, z]: [f64; 3]) -> [f64; 3] {
    matrix.map(|[a, b, c]| a.mul_add(x, b.mul_add(y, c * z)))
}

/// To red, green and blue in proportion to the light. The numbers are those of CSS Color 4.
fn oklab_to_linear(lightness: f64, a: f64, b: f64) -> [f64; 3] {
    let cone = transform(
        [
            [1.0, 0.396_337_777_4, 0.215_803_757_3],
            [1.0, -0.105_561_345_8, -0.063_854_172_8],
            [1.0, -0.089_484_177_5, -1.291_485_548],
        ],
        [lightness, a, b],
    );
    transform(
        [
            [4.076_741_662_1, -3.307_711_591_3, 0.230_969_929_2],
            [-1.268_438_004_6, 2.609_757_401_1, -0.341_319_396_5],
            [-0.004_196_086_3, -0.703_418_614_7, 1.707_614_701],
        ],
        cone.map(|value| value.powi(3)),
    )
}

fn lab_to_linear(lightness: f64, a: f64, b: f64) -> [f64; 3] {
    let y = (lightness + 16.0) / 116.0;
    let light = |value: f64| {
        let cube = value.powi(3);
        if cube > 216.0 / 24389.0 {
            cube
        } else {
            116.0_f64.mul_add(value, -16.0) / (24389.0 / 27.0)
        }
    };
    // From the white of D50 to the red, green and blue of D65.
    transform(
        [
            [3.134_135_852_9, -1.617_386_321_4, -0.490_662_216_4],
            [-0.978_795_502_9, 1.916_254_377_4, 0.033_442_731_2],
            [0.071_955_379_9, -0.228_976_827_9, 1.405_386_058_4],
        ],
        [light(y + a / 500.0) * 0.964_295_676, light(y), light(y - b / 200.0) * 0.825_104_603],
    )
}

/// `rgb(1 2 3 / 50%)` and the like, from the name and what is in the parentheses.
fn function(name: &str, arguments: &str) -> Option<Rgba> {
    // JSON has no number for what a channel of `1e999` comes to.
    converted(name, arguments).filter(|color| color.iter().all(|channel| channel.is_finite()))
}

fn converted(name: &str, arguments: &str) -> Option<Rgba> {
    let parts: Vec<&str> = arguments
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '/'))
        .filter(|part| !part.is_empty())
        .collect();
    // A number, or a percentage of `whole`.
    let number = |part: &str, whole: f64| -> Option<f64> {
        match part.strip_suffix('%') {
            Some(percent) => Some(percent.parse::<f64>().ok()? / 100.0 * whole),
            None => part.trim_end_matches("deg").parse().ok(),
        }
    };
    let alpha = match parts.len() {
        3 => 1.0,
        4 => number(parts[3], 1.0)?.clamp(0.0, 1.0),
        _ => return None,
    };
    match name {
        "rgb" | "rgba" => {
            let channel = |part| Some((number(part, 255.0)? / 255.0).clamp(0.0, 1.0));
            Some([channel(parts[0])?, channel(parts[1])?, channel(parts[2])?, alpha])
        }
        "hsl" | "hsla" => {
            let hue = number(parts[0], 360.0)?.rem_euclid(360.0) / 30.0;
            let saturation = (number(parts[1], 100.0)? / 100.0).clamp(0.0, 1.0);
            let lightness = (number(parts[2], 100.0)? / 100.0).clamp(0.0, 1.0);
            let amount = saturation * lightness.min(1.0 - lightness);
            let channel = |n: f64| {
                let k = (n + hue) % 12.0;
                amount.mul_add(-(k - 3.0).min(9.0 - k).clamp(-1.0, 1.0), lightness)
            };
            Some([channel(0.0), channel(8.0), channel(4.0), alpha])
        }
        "oklab" | "oklch" | "lab" | "lch" => {
            let is_ok = name.starts_with("ok");
            let is_polar = name.ends_with("ch");
            let lightness = number(parts[0], if is_ok { 1.0 } else { 100.0 })?;
            let whole = match (is_ok, is_polar) {
                (true, _) => 0.4,
                (false, true) => 150.0,
                (false, false) => 125.0,
            };
            let first = number(parts[1], whole)?;
            let (a, b) = if is_polar {
                let hue = if parts[2] == "none" { 0.0 } else { number(parts[2], 360.0)? };
                let (sin, cos) = hue.to_radians().sin_cos();
                (first * cos, first * sin)
            } else {
                (first, number(parts[2], whole)?)
            };
            let linear = if is_ok {
                oklab_to_linear(lightness, a, b)
            } else {
                lab_to_linear(lightness, a, b)
            };
            let [red, green, blue] = linear.map(|value| {
                let value = value.clamp(0.0, 1.0);
                if value <= 0.003_130_8 {
                    value * 12.92
                } else {
                    1.055_f64.mul_add(value.powf(1.0 / 2.4), -0.055)
                }
            });
            Some([red, green, blue, alpha])
        }
        _ => None,
    }
}

fn named(word: &str) -> Option<Rgba> {
    let mut names = NAMED.split_ascii_whitespace();
    let mut pairs = std::iter::from_fn(|| Some((names.next()?, names.next()?)));
    hex(pairs.find(|(name, _)| name.eq_ignore_ascii_case(word))?.1)
}

/// Whether the word is a color on its own.
pub fn is_name(word: &str) -> bool {
    word.eq_ignore_ascii_case("transparent")
        || word.eq_ignore_ascii_case("currentcolor")
        || named(word).is_some()
}

/// The color of a value if it has only one, whatever its opacity. None if one of them is not known until the page is
/// shown.
pub fn only(value: &str) -> Option<Rgba> {
    let mut value = value.to_ascii_lowercase();
    // `color-mix(in oklab, red 50%, transparent)` is a color with an opacity.
    while let Some(start) = value.find("color-mix(in ") {
        let inner = value[start..].split_once(',').map(|(_, inner)| inner.trim_start())?;
        let (mixed, rest) = inner.split_once("%, transparent)")?;
        let (color, percent) = mixed.rsplit_once(' ')?;
        let [red, green, blue, _] = only(color)?;
        let alpha = percent.parse::<f64>().ok()? / 100.0;
        let channels = [red, green, blue].map(|channel| channel * 255.0);
        let plain = format!("rgb({} {} {} / {alpha})", channels[0], channels[1], channels[2]);
        value = format!("{}{plain}{rest}", &value[..start]);
    }
    // The light one of the two is shown.
    while let Some(start) = value.find("light-dark(") {
        let inner = &value[start + "light-dark(".len()..];
        let (mut open, mut comma, mut end) = (1, None, None);
        for (i, b) in inner.bytes().enumerate() {
            open += i32::from(b == b'(') - i32::from(b == b')');
            if b == b',' && open == 1 {
                comma = comma.or(Some(i));
            }
            if open == 0 {
                end = Some(i);
                break;
            }
        }
        value = format!("{}{}{}", &value[..start], &inner[..comma?], &inner[end? + 1..]);
    }
    let is_part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if value.split(|c| !is_part(c)).any(|word| matches!(word, "transparent" | "currentcolor")) {
        return None;
    }
    let found = colors(&value);
    let (_, first) = *found.first()?;
    found.iter().all(|(_, color)| color[..3] == first[..3]).then_some(first)
}

/// The colors in a declaration's value.
fn colors(value: &str) -> Vec<(Span, Rgba)> {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let mut result = Vec::new();
    let mut pos = 0;
    while pos < value.len() {
        let rest = &value[pos..];
        let first = rest.chars().next().unwrap_or(' ');
        // Strings and URLs have words of their own.
        if matches!(first, '"' | '\'') {
            pos += 1 + rest[1..].find(first).map_or(rest.len() - 1, |n| n + 1);
            continue;
        }
        if first != '#' && !is_word(first) {
            // `$red` and `@red` are variables.
            pos += first.len_utf8();
            if matches!(first, '$' | '@') {
                pos += value[pos..].find(|c| !is_word(c)).unwrap_or(value.len() - pos);
            }
            continue;
        }
        let sign = usize::from(first == '#');
        let length = rest[sign..].find(|c| !is_word(c)).map_or(rest.len(), |n| sign + n);
        let word = &rest[..length];
        let mut end = pos + length;
        let color = if sign == 1 {
            hex(&word[1..])
        } else if rest[length..].starts_with('(') {
            let close = rest[length..].find(')').map_or(rest.len(), |n| length + n);
            if word == "url" {
                pos += close;
                continue;
            }
            let color = function(word, &rest[length + 1..close.max(length + 1)]);
            if color.is_some() {
                end = (pos + close + 1).min(value.len());
            }
            color
        } else {
            named(word)
        };
        if let Some(color) = color {
            result.push((Span::new(pos, end), color));
        }
        pos = end.max(pos + 1);
    }
    result
}

fn object(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Object(entries.into_iter().map(|(key, value)| (key.to_string(), value)).collect())
}

impl Workspace {
    pub(crate) fn document_colors(&self, document: &Document) -> Value {
        let mut result = Vec::new();
        let mut add = |span: Span, color: Rgba| {
            let names = ["red", "green", "blue", "alpha"];
            let color = names.into_iter().zip(color.map(Value::Number));
            result.push(object([
                ("range", document.range(span).to_json()),
                ("color", object(color)),
            ]));
        };
        for style in document.styles() {
            for node in style.sheet.nodes.iter().filter(|node| node.kind == NodeKind::Declaration) {
                for (span, color) in colors(node.value.text(style.source)) {
                    add(span.shifted(node.value.start + style.start), color);
                }
            }
        }
        for (span, color) in self.utility_colors(document) {
            add(span, color);
        }
        Value::Array(result)
    }
}

/// The ways to write a color, for the class that a request is about: `text-[#fff]` stays a class, and one with a name
/// from the theme has no other color.
pub fn in_class(document: &Document, params: &Value, colors: Value) -> Value {
    let range = match params {
        Value::Object(params) => params.get("range"),
        _ => None,
    };
    let Some(range) = range.and_then(|range| lsproto::Range::from_json(range).ok()) else {
        return colors;
    };
    let (start, end) = crate::rename::offsets(document, range);
    let span = Span::new(start, end);
    let mut classes =
        lists::all(document).into_iter().flat_map(|list| lists::words(&document.text, list));
    let Some((_, class)) = classes.find(|(place, _)| *place == span) else {
        return colors;
    };
    // A color that is all of the value, not one of a function's two.
    let is_color = |text: &str| {
        let value = value::decode(text).unwrap_or_default();
        // Tailwind's own server leaves the others as they are.
        (!value.contains('(') || value.starts_with("rgb") || value.starts_with("hsl"))
            && matches!(&*self::colors(&value), [(span, _)] if *span == Span::new(0, value.len()))
    };
    // The brackets of the variants are not of the color.
    let base = value::segment(class, b':').pop().unwrap_or_default();
    let written =
        base.split_once("-[").filter(|(_, rest)| rest.strip_suffix(']').is_some_and(is_color));
    let Some((utility, _)) = written else {
        return Value::Array(Vec::new());
    };
    let lead = &class[..class.len() - base.len()];
    let Value::Array(mut colors) = colors else {
        return Value::Null;
    };
    for color in &mut colors {
        if let Value::Object(color) = color
            && let Some(Value::String(label)) = color.get_mut("label")
        {
            *label = format!("{lead}{utility}-[{}]", label.replace(" / ", "/").replace(' ', "_"));
        }
    }
    Value::Array(colors)
}

/// The ways to write the color of a request's params.
pub fn presentations(params: &Value) -> Value {
    let channel = |name: &str| -> Option<f64> {
        let Value::Object(params) = params else {
            return None;
        };
        let Value::Object(color) = params.get("color")? else {
            return None;
        };
        match color.get(name)? {
            Value::Number(value) => Some(*value),
            _ => None,
        }
    };
    let (Some(red), Some(green), Some(blue)) = (channel("red"), channel("green"), channel("blue"))
    else {
        return Value::Array(Vec::new());
    };
    let alpha = channel("alpha").unwrap_or(1.0);
    let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b) = (byte(red), byte(green), byte(blue));
    let labels = if alpha < 1.0 {
        let percent = (alpha * 100.0).round();
        [
            format!("#{r:02x}{g:02x}{b:02x}{:02x}", byte(alpha)),
            format!("rgb({r} {g} {b} / {percent}%)"),
            format!("{} / {percent}%)", hsl(red, green, blue).trim_end_matches(')')),
        ]
    } else {
        [format!("#{r:02x}{g:02x}{b:02x}"), format!("rgb({r} {g} {b})"), hsl(red, green, blue)]
    };
    Value::Array(
        labels.into_iter().map(|label| object([("label", Value::String(label))])).collect(),
    )
}

fn hsl(red: f64, green: f64, blue: f64) -> String {
    let (max, min) = (red.max(green).max(blue), red.min(green).min(blue));
    let lightness = f64::midpoint(max, min);
    let range = max - min;
    let (hue, saturation) = if range == 0.0 {
        (0.0, 0.0)
    } else {
        let hue = if red >= green && red >= blue {
            ((green - blue) / range).rem_euclid(6.0)
        } else if green >= blue {
            (blue - red) / range + 2.0
        } else {
            (red - green) / range + 4.0
        };
        (hue * 60.0, range / (1.0 - 2.0_f64.mul_add(lightness, -1.0).abs()))
    };
    let percent = |value: f64| (value * 100.0).round();
    format!("hsl({} {}% {}%)", hue.round(), percent(saturation), percent(lightness))
}
