//! Localisation (Laravel's `__()` / lang files). The API speaks English and Greek.
//!
//! * The locale comes from `Accept-Language` (the SPA sends the user's choice) and lives in a
//!   task-local for the duration of the request, so errors can be rendered in the caller's
//!   language anywhere, including `IntoResponse`, without threading it through every call.
//! * Messages are keys plus named arguments (`Msg`); they are rendered only at the edge
//!   (HTTP response, WebSocket frame). Every response also carries the key as a stable
//!   machine-readable `code`, so clients never have to parse human text.
//! * Catalogs are `lang/<locale>.json`, compiled into the binary. A unit test keeps their key
//!   sets identical, so a missing translation fails the build's tests, not production.

use std::{borrow::Cow, collections::HashMap, future::Future, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    #[default]
    En,
    El,
}

impl Locale {
    pub const ALL: [Locale; 2] = [Locale::En, Locale::El];

    pub fn as_str(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::El => "el",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let primary = raw.trim().split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Locale::En),
            "el" | "gr" => Some(Locale::El),
            _ => None,
        }
    }

    /// RFC 9110 `Accept-Language`: the supported language with the highest q-value wins;
    /// ties keep header order. Anything unparsable falls back to English.
    pub fn from_accept_language(header: Option<&str>) -> Self {
        let Some(header) = header else { return Locale::default() };
        let mut best: Option<(Locale, f32)> = None;
        for part in header.split(',').take(16) {
            let mut pieces = part.split(';');
            let Some(locale) = pieces.next().and_then(Locale::parse) else { continue };
            let q = pieces.find_map(|p| p.trim().strip_prefix("q=").and_then(|q| q.trim().parse::<f32>().ok())).unwrap_or(1.0);
            if q > 0.0 && best.is_none_or(|(_, bq)| q > bq) {
                best = Some((locale, q));
            }
        }
        best.map(|(l, _)| l).unwrap_or_default()
    }
}

/// What a request carries everywhere: its language and its id (shown on 5xx for support)
#[derive(Debug, Clone, Default)]
pub struct RequestContext {
    pub locale: Locale,
    pub request_id: Option<String>,
}

tokio::task_local! {
    static CONTEXT: RequestContext;
}

/// Runs `fut` with `ctx` as the current request context
pub async fn scope<F: Future>(ctx: RequestContext, fut: F) -> F::Output {
    CONTEXT.scope(ctx, fut).await
}

pub fn locale() -> Locale {
    CONTEXT.try_with(|c| c.locale).unwrap_or_default()
}

pub fn request_id() -> Option<String> {
    CONTEXT.try_with(|c| c.request_id.clone()).ok().flatten()
}

type Catalog = HashMap<String, String>;

fn load(raw: &str, name: &str) -> Catalog {
    // A broken catalog is a build defect: the `catalogs_parse` test fails long before this could
    serde_json::from_str(raw).unwrap_or_else(|e| panic!("lang/{name}.json is invalid: {e}"))
}

static EN: LazyLock<Catalog> = LazyLock::new(|| load(include_str!("../../lang/en.json"), "en"));
static EL: LazyLock<Catalog> = LazyLock::new(|| load(include_str!("../../lang/el.json"), "el"));

fn catalog(locale: Locale) -> &'static Catalog {
    match locale {
        Locale::En => &EN,
        Locale::El => &EL,
    }
}

/// Looks a key up (falling back to English, then to the key itself) and fills `{name}` slots
pub fn translate(locale: Locale, key: &str, args: &[(&'static str, String)]) -> String {
    let template = catalog(locale).get(key).or_else(|| EN.get(key)).map(String::as_str).unwrap_or(key);
    if args.is_empty() {
        return template.to_owned();
    }
    let mut out = template.to_owned();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// A translatable message: a catalog key plus named arguments
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    pub key: Cow<'static, str>,
    pub args: Vec<(&'static str, String)>,
}

impl Msg {
    pub fn new(key: impl Into<Cow<'static, str>>) -> Self {
        Self { key: key.into(), args: Vec::new() }
    }

    pub fn arg(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.push((name, value.to_string()));
        self
    }

    pub fn render(&self, locale: Locale) -> String {
        translate(locale, &self.key, &self.args)
    }
}

impl From<&'static str> for Msg {
    fn from(key: &'static str) -> Self {
        Msg::new(key)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn catalogs_parse_and_have_the_same_keys() {
        let en: BTreeSet<_> = EN.keys().collect();
        let el: BTreeSet<_> = EL.keys().collect();
        let missing_el: Vec<_> = en.difference(&el).collect();
        let missing_en: Vec<_> = el.difference(&en).collect();
        assert!(missing_el.is_empty(), "keys missing in lang/el.json: {missing_el:?}");
        assert!(missing_en.is_empty(), "keys missing in lang/en.json: {missing_en:?}");
    }

    #[test]
    fn placeholders_match_between_languages() {
        let slots = |s: &str| -> BTreeSet<String> {
            s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(name, _)| name.to_owned())).collect()
        };
        for (key, en) in EN.iter() {
            let el = &EL[key];
            assert_eq!(slots(en), slots(el), "placeholders differ for {key}");
        }
    }

    #[test]
    fn accept_language() {
        assert_eq!(Locale::from_accept_language(None), Locale::En);
        assert_eq!(Locale::from_accept_language(Some("el-GR,el;q=0.9,en;q=0.8")), Locale::El);
        assert_eq!(Locale::from_accept_language(Some("en-US,el;q=0.5")), Locale::En);
        assert_eq!(Locale::from_accept_language(Some("fr-FR,el;q=0.4,en;q=0.3")), Locale::El);
        assert_eq!(Locale::from_accept_language(Some("de")), Locale::En);
        assert_eq!(Locale::from_accept_language(Some("el;q=0")), Locale::En);
    }

    #[test]
    fn renders_arguments_and_falls_back() {
        assert_eq!(translate(Locale::El, "no.such.key", &[]), "no.such.key");
        let msg = Msg::new("orders.only_left").arg("count", 3).arg("name", "Lamp");
        assert!(msg.render(Locale::En).contains('3'));
        assert!(msg.render(Locale::El).contains("Lamp"));
    }
}
