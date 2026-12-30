//! What CSS and HTML themselves define. The tables come from `tools/web-data.mjs`; what they lack is here.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;

/// A name and what it means.
pub struct Item {
    pub name: &'static str,
    /// The page on MDN, below `/docs/Web/`.
    page: &'static str,
    description: &'static str,
}

impl Item {
    pub fn documentation(&self) -> Option<String> {
        document(self.description, "", self.page)
    }
}

pub struct Property {
    pub item: Item,
    /// From 0 to 99.
    pub relevance: u8,
    /// Kinds of values, such as `color length`.
    restrictions: &'static str,
    syntax: &'static str,
    pub values: Vec<Item>,
}

impl Property {
    pub fn accepts(&self, kind: &str) -> bool {
        self.restrictions.split(' ').any(|restriction| restriction == kind)
    }

    /// Whether it takes one kind of value and no other.
    pub fn is_only(&self, kind: &str) -> bool {
        self.restrictions == kind
    }

    pub fn documentation(&self) -> Option<String> {
        document(self.item.description, self.syntax, self.item.page)
    }
}

pub struct Css {
    pub properties: Vec<Property>,
    by_name: FxHashMap<&'static str, u32>,
    pub at_rules: Vec<Item>,
    pub pseudo_classes: Vec<Item>,
    pub pseudo_elements: Vec<Item>,
}

impl Css {
    /// Whether a property has the name, in any case.
    pub fn is_property(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        self.by_name.contains_key(name.as_str()) || UNLISTED.contains(&name.as_str())
    }

    pub fn property(&self, name: &str) -> Option<&Property> {
        self.by_name.get(name).map(|&i| &self.properties[i as usize])
    }
}

pub struct Attribute {
    pub item: Item,
    /// Whether it means something without a value.
    pub is_flag: bool,
    values: &'static str,
}

pub struct Tag {
    pub item: Item,
    pub attributes: Vec<Attribute>,
}

pub struct Html {
    pub tags: Vec<Tag>,
    pub global: Vec<Attribute>,
    sets: FxHashMap<&'static str, &'static str>,
    /// The names of characters: `nbsp`.
    pub entities: Vec<(&'static str, String)>,
}

fn document(description: &str, syntax: &str, page: &str) -> Option<String> {
    let mut parts = Vec::new();
    if !description.is_empty() {
        parts.push(description.to_string());
    }
    if !syntax.is_empty() {
        parts.push(format!("Syntax: `{syntax}`"));
    }
    if !page.is_empty() {
        parts.push(format!("[MDN Reference](https://developer.mozilla.org/docs/Web/{page})"));
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// Read when the first stylesheet asks for it: a project without one does not pay for it.
pub fn css() -> &'static Css {
    static CSS: OnceLock<Css> = OnceLock::new();
    CSS.get_or_init(|| {
        let mut css = Css {
            properties: Vec::new(),
            by_name: FxHashMap::default(),
            at_rules: Vec::new(),
            pseudo_classes: Vec::new(),
            pseudo_elements: Vec::new(),
        };
        for line in include_str!("../data/css.tsv").lines() {
            let mut fields = line.split('\t');
            let mut next = || fields.next().unwrap_or_default();
            let (kind, name) = (next(), next());
            match kind {
                "p" => {
                    let relevance = next().parse().unwrap_or(50);
                    let restrictions = next();
                    let page = next();
                    let syntax = next();
                    css.by_name.insert(name, css.properties.len() as u32);
                    css.properties.push(Property {
                        item: Item { name, page, description: next() },
                        relevance,
                        restrictions,
                        syntax,
                        values: Vec::new(),
                    });
                }
                "v" => {
                    if let Some(property) = css.properties.last_mut() {
                        property.values.push(Item { name, page: "", description: next() });
                    }
                }
                _ => {
                    let list = match kind {
                        "@" => &mut css.at_rules,
                        ":" => &mut css.pseudo_classes,
                        _ => &mut css.pseudo_elements,
                    };
                    list.push(Item { name, page: next(), description: next() });
                }
            }
        }
        css
    })
}

pub fn html() -> &'static Html {
    static HTML: OnceLock<Html> = OnceLock::new();
    HTML.get_or_init(|| {
        let mut html = Html {
            tags: Vec::new(),
            global: Vec::new(),
            sets: FxHashMap::default(),
            entities: Vec::new(),
        };
        let mut is_global = false;
        for line in include_str!("../data/html.tsv").lines() {
            let mut fields = line.split('\t');
            let mut next = || fields.next().unwrap_or_default();
            let (kind, name) = (next(), next());
            match kind {
                "t" => {
                    next();
                    let item = Item { name, page: next(), description: next() };
                    html.tags.push(Tag { item, attributes: Vec::new() });
                }
                "g" => is_global = true,
                "e" => {
                    let codes = next().split(' ');
                    let characters = codes
                        .filter_map(|code| char::from_u32(u32::from_str_radix(code, 16).ok()?));
                    html.entities.push((name, characters.collect()));
                }
                "a" => {
                    let values = next();
                    let attribute = Attribute {
                        item: Item { name, page: "", description: next() },
                        is_flag: values.is_empty() || FLAGS.contains(&name),
                        values: values.trim_start_matches('='),
                    };
                    match html.tags.last_mut() {
                        Some(tag) if !is_global => tag.attributes.push(attribute),
                        _ => html.global.push(attribute),
                    }
                }
                _ => {
                    html.sets.insert(name, next());
                }
            }
        }
        html
    })
}

/// Of the attributes for all elements, those the table does not mark.
const FLAGS: [&str; 5] = ["autofocus", "hidden", "inert", "itemscope", "popover"];

/// Values the tables lack; an element narrows the attribute.
const VALUES: &[(&str, &str, &str)] = &[
    ("script", "type", "module importmap text/javascript speculationrules"),
    (
        "link",
        "rel",
        "stylesheet icon preload preconnect modulepreload manifest canonical alternate dns-prefetch prefetch",
    ),
    ("link", "as", "font image script style fetch document audio video track worker"),
    ("a", "rel", "noopener noreferrer nofollow external"),
    ("meta", "charset", "utf-8"),
    ("", "lang", "en zh-CN zh-TW ja ko de fr es pt ru"),
    ("", "dir", "ltr rtl auto"),
    ("", "draggable", "true false"),
    ("", "contenteditable", "true false plaintext-only"),
    ("", "spellcheck", "true false"),
    ("", "translate", "yes no"),
    ("", "hidden", "until-found"),
    ("", "popover", "auto manual hint"),
    ("", "popovertargetaction", "toggle show hide"),
    ("", "autocapitalize", "none sentences words characters"),
    ("", "inputmode", "none text decimal numeric tel search email url"),
    ("", "enterkeyhint", "enter done go next previous search send"),
    (
        "",
        "role",
        "alert alertdialog application article banner blockquote button caption cell checkbox code columnheader combobox \
         complementary contentinfo definition deletion dialog document emphasis feed figure form generic grid gridcell \
         group heading img insertion link list listbox listitem log main marquee math menu menubar menuitem \
         menuitemcheckbox menuitemradio meter navigation none note option paragraph presentation progressbar radio \
         radiogroup region row rowgroup rowheader scrollbar search searchbox separator slider spinbutton status strong \
         subscript superscript switch tab table tablist tabpanel term textbox time timer toolbar tooltip tree \
         treegrid treeitem",
    ),
];

impl Html {
    pub fn tag(&self, name: &str) -> Option<&Tag> {
        self.tags.iter().find(|tag| tag.item.name == name)
    }

    /// The attributes only the element has, and those every element has.
    pub fn attributes(&self, tag: &str) -> impl Iterator<Item = &Attribute> {
        self.tag(tag).into_iter().flat_map(|tag| &tag.attributes).chain(&self.global)
    }

    pub fn attribute(&self, tag: &str, name: &str) -> Option<&Attribute> {
        self.attributes(tag).find(|attribute| attribute.item.name == name)
    }

    pub fn values(&self, tag: &str, name: &str) -> impl Iterator<Item = &'static str> {
        let listed = VALUES
            .iter()
            .find(|(element, attribute, _)| {
                *attribute == name && (element.is_empty() || *element == tag)
            })
            .map(|(_, _, values)| *values);
        let set = || self.sets.get(self.attribute(tag, name)?.values).copied();
        listed.or_else(set).unwrap_or_default().split(' ').filter(|value| !value.is_empty())
    }
}

pub const GLOBAL_VALUES: &[&str] = &["inherit", "initial", "unset", "revert", "revert-layer"];

pub const COLOR_KEYWORDS: [&str; 2] = ["currentColor", "transparent"];

pub const COLOR_FUNCTIONS: [&str; 10] = [
    "rgb()",
    "hsl()",
    "hwb()",
    "lab()",
    "lch()",
    "oklab()",
    "oklch()",
    "color()",
    "color-mix()",
    "light-dark()",
];

/// Values for each kind a property accepts (`Property::accepts`).
pub const KINDS: &[(&str, &str)] = &[
    ("length", "calc() clamp() max() min() env()"),
    ("percentage", "calc()"),
    ("number", "calc()"),
    ("time", "calc()"),
    ("angle", "calc()"),
    (
        "image",
        "url() linear-gradient() radial-gradient() conic-gradient() repeating-linear-gradient() \
         repeating-radial-gradient() image-set()",
    ),
    ("url", "url()"),
    (
        "timing-function",
        "ease ease-in ease-out ease-in-out linear step-start step-end cubic-bezier() steps() linear()",
    ),
    ("line-style", "solid dashed dotted double none hidden groove ridge inset outset"),
    ("line-width", "thin medium thick"),
    ("position", "center top right bottom left"),
    ("repeat", "no-repeat repeat repeat-x repeat-y round space"),
    ("box", "border-box padding-box content-box"),
    ("geometry-box", "border-box padding-box content-box margin-box fill-box stroke-box view-box"),
    ("shape", "circle() ellipse() inset() polygon() path()"),
    (
        "font",
        "sans-serif serif monospace system-ui ui-sans-serif ui-serif ui-monospace ui-rounded cursive fantasy \
         -apple-system Arial Helvetica Georgia Verdana",
    ),
];

/// Values of properties whose table has none for their parts.
pub const EXTRA_VALUES: &[(&str, &str)] = &[
    ("grid-template-columns", "repeat() minmax() auto min-content max-content fit-content() 1fr"),
    ("grid-template-rows", "repeat() minmax() auto min-content max-content fit-content() 1fr"),
    ("grid-auto-columns", "minmax() auto min-content max-content"),
    ("grid-auto-rows", "minmax() auto min-content max-content"),
    ("filter", "blur() brightness() contrast() drop-shadow() grayscale() opacity() saturate()"),
    (
        "backdrop-filter",
        "blur() brightness() contrast() drop-shadow() grayscale() opacity() saturate()",
    ),
    ("content", "\"\" attr() counter() none normal"),
    ("transition", "all"),
];

const LENGTHS: &str = "px rem em vh vw dvh svh lvh vmin vmax ch ex lh cqw cqi cqh cm mm in pt";

/// Units for a number, the likely ones first.
pub fn units(property: Option<&Property>) -> Vec<&'static str> {
    const UNITS: &[(&str, &str)] =
        &[("length", LENGTHS), ("percentage", "%"), ("time", "ms s"), ("angle", "deg turn rad")];
    let mut units: Vec<&str> = UNITS
        .iter()
        .filter(|(kind, _)| property.is_some_and(|property| property.accepts(kind)))
        .flat_map(|(_, units)| units.split(' '))
        .collect();
    if property.is_some_and(|property| property.item.name.starts_with("grid")) {
        units.insert(0, "fr");
    }
    if units.is_empty() && property.is_none_or(|property| !property.accepts("number")) {
        units = "px rem em % vh vw s ms deg fr".split(' ').collect();
    }
    units
}

/// Properties the table lacks: old names of others, those of CSS Modules and SVG, and new ones.
const UNLISTED: &[&str] = &[
    "app-region",
    "azimuth",
    "block-ellipsis",
    "block-step",
    "box-flex",
    "box-orient",
    "clip",
    "color-adjust",
    "color-interpolation",
    "color-rendering",
    "composes",
    "continue",
    "font-stretch",
    "grid-column-gap",
    "grid-gap",
    "grid-lanes",
    "grid-row-gap",
    "ime-mode",
    "inset-area",
    "interpolate-size",
    "margin-trim",
    "max-lines",
    "overlay",
    "page-break-after",
    "page-break-before",
    "page-break-inside",
    "scroll-initial-target",
    "scroll-snap-coordinate",
    "scroll-snap-destination",
    "scroll-snap-points-x",
    "scroll-snap-points-y",
    "scroll-snap-type-x",
    "scroll-snap-type-y",
    "speak",
    "tap-highlight-color",
    "text-decoration-skip",
    "text-fill-color",
    "text-size-adjust",
    "text-spacing-trim",
    "user-modify",
];

/// What `@media` and `@container` ask for, with the values of those that have a fixed set.
pub const MEDIA_FEATURES: &[(&str, &str)] = &[
    ("min-width", ""),
    ("max-width", ""),
    ("width", ""),
    ("min-height", ""),
    ("max-height", ""),
    ("height", ""),
    ("prefers-color-scheme", "dark light"),
    ("prefers-reduced-motion", "reduce no-preference"),
    ("prefers-contrast", "more less custom no-preference"),
    ("prefers-reduced-transparency", "reduce no-preference"),
    ("orientation", "portrait landscape"),
    ("hover", "hover none"),
    ("any-hover", "hover none"),
    ("pointer", "fine coarse none"),
    ("any-pointer", "fine coarse none"),
    ("aspect-ratio", ""),
    ("min-aspect-ratio", ""),
    ("max-aspect-ratio", ""),
    ("min-resolution", ""),
    ("max-resolution", ""),
    ("resolution", ""),
    ("display-mode", "standalone fullscreen minimal-ui browser"),
    ("color-gamut", "srgb p3 rec2020"),
    ("dynamic-range", "standard high"),
    ("forced-colors", "active none"),
    ("inverted-colors", "inverted none"),
    ("scripting", "enabled initial-only none"),
    ("update", "fast slow none"),
    ("overflow-block", "scroll paged none"),
    ("overflow-inline", "scroll none"),
    ("prefers-reduced-data", "reduce no-preference"),
    ("video-dynamic-range", "standard high"),
    ("video-color-gamut", "srgb p3 rec2020"),
    ("environment-blending", "opaque additive subtractive"),
    ("nav-controls", "none back"),
    ("horizontal-viewport-segments", ""),
    ("vertical-viewport-segments", ""),
    ("shape", "rect round"),
    ("scan", "interlace progressive"),
    ("grid", "0 1"),
    ("color", ""),
    ("color-index", ""),
    ("monochrome", ""),
    ("device-width", ""),
    ("device-height", ""),
    ("device-aspect-ratio", ""),
];

pub const MEDIA_TYPES: [&str; 7] = ["screen", "print", "all", "and", "not", "only", "or"];

pub const SCSS_AT_RULES: [&str; 16] = [
    "use", "forward", "mixin", "include", "function", "return", "extend", "if", "else", "each",
    "for", "while", "debug", "error", "warn", "at-root",
];

/// The modules of Sass.
pub const SASS_MODULES: &[(&str, &str)] = &[
    (
        "math",
        "abs ceil clamp cos compatible div e floor hypot is-unitless log max min percentage pi pow random round sin \
         sqrt tan unit",
    ),
    (
        "color",
        "adjust alpha blue change channel complement grayscale green hue invert is-in-gamut lightness mix red \
         saturation scale space to-gamut to-space",
    ),
    ("list", "append index is-bracketed join length nth separator set-nth slash zip"),
    ("map", "deep-merge deep-remove get has-key keys merge remove set values"),
    (
        "string",
        "index insert length quote slice split to-lower-case to-upper-case unique-id unquote",
    ),
    ("selector", "append extend is-superselector nest parse replace simple-selectors unify"),
    (
        "meta",
        "apply call content-exists feature-exists function-exists get-function get-mixin global-variable-exists \
         inspect keywords load-css mixin-exists module-functions module-variables type-of variable-exists",
    ),
];

/// Functions of Less that are used for colors and numbers.
pub const LESS_FUNCTIONS: &str = "lighten() darken() saturate() desaturate() fade() fadein() fadeout() spin() mix() \
                                  tint() shade() contrast() percentage() ceil() floor() round() e() unit() if() range() \
                                  boolean() length() extract() each() escape() replace() convert() abs() acos() asin() \
                                  atan() cos() sin() tan() sqrt() pi() pow() mod() min() max() greyscale() multiply() \
                                  screen() overlay() hue() saturation() lightness() red() green() blue() alpha() luma() \
                                  isnumber() isstring() iscolor() iskeyword() isurl() ispixel() isem() ispercentage()";

/// The functions of Sass that need no module.
pub const SCSS_FUNCTIONS: &str = "if() unquote() quote() str-length() str-insert() str-index() str-slice() \
                                  to-upper-case() to-lower-case() percentage() round() ceil() floor() abs() min() max() \
                                  random() length() nth() set-nth() join() append() zip() index() list-separator() \
                                  map-get() map-merge() map-remove() map-keys() map-values() map-has-key() keywords() \
                                  feature-exists() variable-exists() global-variable-exists() function-exists() \
                                  mixin-exists() inspect() type-of() unit() unitless() comparable() call() lighten() \
                                  darken() mix() rgba() scale-color() adjust-color() change-color() \
                                  selector-nest() selector-append() selector-extend() selector-replace() \
                                  selector-unify() is-superselector() simple-selectors() selector-parse()";
