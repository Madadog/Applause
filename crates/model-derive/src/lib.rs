//! **`#[derive(Commands)]`** — the command registry, generated.
//!
//! # What it generates
//!
//! A command needs a kind tag, an `ALL` list, an id, a title, a category and a
//! parameter schema — all restatements of the variant itself. This derive
//! generates them, so adding a command means writing only what a compiler
//! cannot work out: its **semantics** (`apply`) and its **diff**.
//!
//! # What it can't get wrong
//!
//! Parameter *names* come from the fields themselves, so a schema cannot
//! disagree with the variant it describes.
//!
//! # Shape
//!
//! ```ignore
//! #[derive(Commands)]
//! #[commands(domain = "track", category = Track)]
//! pub enum TrackCommand {
//!     /// Doc comments are free-form; the title comes from the name or the attribute.
//!     Rename { id: TrackId, name: String },
//!
//!     #[cmd(title = "Set Fader")]
//!     SetGain { id: TrackId, #[param(min = -60.0, max = 24.0)] db: f64 },
//! }
//! ```
//!
//! generates `TrackCommandKind` (a parameterless tag), `TrackCommand::kind()`,
//! `TrackCommandKind::ALL`, `::meta()` and `::params()`. The ids are
//! `"track.rename"` and `"track.set-gain"`. And `names`, which says whether a
//! command is about a given track: any named field that is a `TrackId`.
//!
//! # Attributes
//!
//! | on | attribute | effect |
//! |---|---|---|
//! | enum | `domain = "track"` | id prefix. Required. |
//! | enum | `category = Track` | the `Category` variant every command in the enum belongs to. Required. |
//! | variant | `id = "set-gain"` | override the kebab-cased variant name |
//! | variant | `title = "Set Fader"` | override the spaced-out variant name |
//! | variant | `category = Track` | override the enum's category for this one command |
//! | field | `kind = Text` | override the inferred `ParamType` |
//! | field | `min = …`, `max = …` | bounds for an `Int`/`Float` parameter |
//! | field | `options("a", "b")` | make it a closed enum |
//! | field | `skip` | leave it out of the schema |
//!
//! # Inference
//!
//! Types map by their last path segment: `bool`→`Bool`, `String`→`Text`,
//! `f32`/`f64`→`Float`, `usize`→`Index`, other integers→`Int`,
//! `MusicalTime`→`Ticks`, anything ending in `Id`→`Id("Track")`,
//! `Option<T>`→`T` marked optional, `Vec<T>`→`List(T)`, and **anything else**
//! →`Opaque("TypeName")`.
//!
//! `Opaque` rather than a compile error is deliberate. A domain type like
//! `Route` or `PluginRef` is not form-buildable from a schema anyway, and a
//! `ParamType` variant per such type would be one more thing to keep in step.
//! Carrying the type's *name* tells a palette as much, and costs nothing when
//! a new domain type appears.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, Type};

#[proc_macro_derive(Commands, attributes(commands, cmd, param))]
pub fn derive_commands(input: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(input as DeriveInput);
    match expand(input) {
        Ok(ts) => ts.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

/// Where the generated code looks for `CommandMeta` and friends. `applause-model`
/// declares `extern crate self as applause_model;` so this path resolves inside
/// the defining crate too.
fn root() -> TokenStream2 {
    quote!(::applause_model)
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "`Commands` describes a set of commands, so it only applies to an enum",
        ));
    };

    let (domain, category) = enum_attrs(&input)?;
    let root = root();
    let name = &input.ident;
    let vis = &input.vis;
    let kind_name = format_ident!("{}Kind", name);

    let mut kind_variants = Vec::new();
    let mut all = Vec::new();
    let mut kind_arms = Vec::new();
    let mut meta_arms = Vec::new();
    let mut param_arms = Vec::new();
    let mut names_arms = Vec::new();

    for variant in &data.variants {
        let v = &variant.ident;
        let attrs = variant_attrs(variant)?;
        let id = attrs.id.unwrap_or_else(|| kebab(&v.to_string()));
        let full_id = format!("{domain}.{id}");
        let title = attrs.title.unwrap_or_else(|| spaced(&v.to_string()));
        // A domain module is the real classification; the category is only how a
        // palette groups things for a person scanning a list, so a command may
        // file itself elsewhere (`routing.set-master-gain` reads as a Track
        // command to anyone looking for it).
        let category = attrs.category.clone().unwrap_or_else(|| category.clone());

        kind_variants.push(quote!(#v));
        all.push(quote!(#kind_name::#v));

        // The match arm ignores whatever payload shape the variant has, so
        // `kind()` keeps working when a field is added.
        let pattern = match &variant.fields {
            Fields::Named(_) => quote!(#name::#v { .. }),
            Fields::Unnamed(_) => quote!(#name::#v(..)),
            Fields::Unit => quote!(#name::#v),
        };
        kind_arms.push(quote!(#pattern => #kind_name::#v));

        // The fields that are a track's id, and of those alone: one inside
        // another type is for whoever knows that type.
        let tracks: Vec<&Ident> = variant
            .fields
            .iter()
            .filter(|f| last_segment(&f.ty).as_deref() == Some("TrackId"))
            .filter_map(|f| f.ident.as_ref())
            .collect();
        if !tracks.is_empty() {
            names_arms.push(quote!(#name::#v { #(#tracks),*, .. } => [#(#tracks),*].contains(&&__asked)));
        }

        meta_arms.push(quote! {
            #kind_name::#v => #root::CommandMeta {
                id: #full_id,
                title: #title,
                category: #root::Category::#category,
            }
        });

        let specs = field_specs(variant, &root)?;
        param_arms.push(quote!(#kind_name::#v => &[#(#specs),*]));
    }

    let kind_doc = format!(
        "Parameterless tags for [`{name}`] — the unit a palette, a keymap or a \
         script enumerates and binds to. Generated by `#[derive(Commands)]`."
    );

    Ok(quote! {
        #[doc = #kind_doc]
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, ::serde::Serialize, ::serde::Deserialize)]
        #vis enum #kind_name {
            #(#kind_variants),*
        }

        impl #name {
            /// This command's parameterless tag.
            pub fn kind(&self) -> #kind_name {
                match self {
                    #(#kind_arms),*
                }
            }
        }

        impl #kind_name {
            /// Every kind, in declaration order.
            pub const ALL: &'static [#kind_name] = &[#(#all),*];

            /// Stable id, human title, and category.
            pub fn meta(self) -> #root::CommandMeta {
                match self {
                    #(#meta_arms),*
                }
            }

            /// The parameter schema — names taken from the variant's own
            /// fields, so it cannot disagree with them.
            pub fn params(self) -> &'static [#root::ParamSpec] {
                match self {
                    #(#param_arms),*
                }
            }
        }

        impl #root::CommandSet for #name {
            type Kind = #kind_name;
            fn kind(&self) -> Self::Kind {
                #name::kind(self)
            }
            fn all() -> &'static [Self::Kind] {
                #kind_name::ALL
            }
            fn meta_of(kind: Self::Kind) -> #root::CommandMeta {
                kind.meta()
            }
            fn params_of(kind: Self::Kind) -> &'static [#root::ParamSpec] {
                kind.params()
            }
            // Not `track`: that is what a field is called, and it would be the
            // field that was then asked about.
            fn names(&self, __asked: #root::TrackId) -> bool {
                let _ = __asked;
                match self {
                    #(#names_arms,)*
                    #[allow(unreachable_patterns)]
                    _ => false,
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Attributes
// ---------------------------------------------------------------------------

fn enum_attrs(input: &DeriveInput) -> syn::Result<(String, Ident)> {
    let mut domain = None;
    let mut category = None;
    for attr in &input.attrs {
        if !attr.path().is_ident("commands") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("domain") {
                domain = Some(meta.value()?.parse::<LitStr>()?.value());
                return Ok(());
            }
            if meta.path.is_ident("category") {
                category = Some(meta.value()?.parse::<Ident>()?);
                return Ok(());
            }
            Err(meta.error("unknown option; expected `domain = \"…\"` or `category = Ident`"))
        })?;
    }
    let domain = domain.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            "missing `#[commands(domain = \"…\")]` — the id prefix. Command ids are \
             referenced by keymaps and scripts, so they are part of the format and \
             have to be stated rather than guessed from the type name.",
        )
    })?;
    let category = category.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            "missing `#[commands(category = …)]` — the `Category` variant these \
             commands are filed under in a palette",
        )
    })?;
    Ok((domain, category))
}

#[derive(Default)]
struct VariantAttrs {
    id: Option<String>,
    title: Option<String>,
    /// Overrides the enum's `category` for this one command.
    category: Option<Ident>,
}

fn variant_attrs(variant: &syn::Variant) -> syn::Result<VariantAttrs> {
    let mut out = VariantAttrs::default();
    for attr in &variant.attrs {
        if !attr.path().is_ident("cmd") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("id") {
                let lit = meta.value()?.parse::<LitStr>()?;
                let id = lit.value();
                // The domain is always prefixed, so a dotted override would
                // produce `marker.marker.retitle`. Caught here because the
                // result still compiles and only a pinned-id test would notice.
                if id.contains('.') {
                    return Err(syn::Error::new(
                        lit.span(),
                        "`id` overrides only the variant part — the domain is prefixed \
                         automatically, so write `id = \"retitle\"`, not `id = \"marker.retitle\"`",
                    ));
                }
                out.id = Some(id);
                return Ok(());
            }
            if meta.path.is_ident("title") {
                out.title = Some(meta.value()?.parse::<LitStr>()?.value());
                return Ok(());
            }
            if meta.path.is_ident("category") {
                out.category = Some(meta.value()?.parse::<Ident>()?);
                return Ok(());
            }
            Err(meta.error(
                "unknown option; expected `id = \"…\"`, `title = \"…\"` or `category = Ident`",
            ))
        })?;
    }
    Ok(out)
}

#[derive(Default)]
struct ParamAttrs {
    kind: Option<Ident>,
    min: Option<TokenStream2>,
    max: Option<TokenStream2>,
    options: Vec<LitStr>,
    skip: bool,
}

fn param_attrs(attrs: &[syn::Attribute]) -> syn::Result<ParamAttrs> {
    let mut out = ParamAttrs::default();
    for attr in attrs {
        if !attr.path().is_ident("param") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("skip") {
                out.skip = true;
                return Ok(());
            }
            if meta.path.is_ident("kind") {
                out.kind = Some(meta.value()?.parse::<Ident>()?);
                return Ok(());
            }
            if meta.path.is_ident("min") {
                let e: syn::Expr = meta.value()?.parse()?;
                out.min = Some(quote!(#e));
                return Ok(());
            }
            if meta.path.is_ident("max") {
                let e: syn::Expr = meta.value()?.parse()?;
                out.max = Some(quote!(#e));
                return Ok(());
            }
            if meta.path.is_ident("options") {
                let content;
                syn::parenthesized!(content in meta.input);
                let list = content
                    .parse_terminated(<LitStr as syn::parse::Parse>::parse, syn::Token![,])?;
                out.options = list.into_iter().collect();
                return Ok(());
            }
            Err(meta.error("unknown option; expected `kind`, `min`, `max`, `options(…)` or `skip`"))
        })?;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Parameter schema
// ---------------------------------------------------------------------------

fn field_specs(variant: &syn::Variant, root: &TokenStream2) -> syn::Result<Vec<TokenStream2>> {
    let mut out = Vec::new();
    let fields: Vec<(String, &syn::Field)> = match &variant.fields {
        Fields::Named(f) => f
            .named
            .iter()
            .map(|f| (f.ident.as_ref().expect("named").to_string(), f))
            .collect(),
        // Positional fields get positional names. Named fields are strongly
        // preferred in the command enums for exactly this reason: `"0"` tells a
        // palette nothing.
        Fields::Unnamed(f) => f
            .unnamed
            .iter()
            .enumerate()
            .map(|(i, f)| (i.to_string(), f))
            .collect(),
        Fields::Unit => Vec::new(),
    };

    for (name, field) in fields {
        let attrs = param_attrs(&field.attrs)?;
        if attrs.skip {
            continue;
        }
        let (ty, optional) = param_type(&field.ty, &attrs, root)?;
        out.push(quote! {
            #root::ParamSpec { name: #name, ty: #ty, optional: #optional }
        });
    }
    Ok(out)
}

/// Work out a field's [`ParamType`], and whether it is optional.
fn param_type(
    ty: &Type,
    attrs: &ParamAttrs,
    root: &TokenStream2,
) -> syn::Result<(TokenStream2, bool)> {
    // `Option<T>` is the same parameter, allowed to be absent.
    if let Some(inner) = generic_arg(ty, "Option") {
        let (t, _) = param_type(inner, attrs, root)?;
        return Ok((t, true));
    }
    if let Some(inner) = generic_arg(ty, "Vec") {
        let (t, _) = param_type(inner, &ParamAttrs::default(), root)?;
        return Ok((quote!(#root::ParamType::List(&#t)), false));
    }

    if !attrs.options.is_empty() {
        let opts = &attrs.options;
        return Ok((
            quote!(#root::ParamType::Enum { options: &[#(#opts),*] }),
            false,
        ));
    }

    // An explicit `kind = …` wins, except that Int/Float still take bounds.
    let seg = last_segment(ty).unwrap_or_default();
    let base = match &attrs.kind {
        Some(k) => k.to_string(),
        None => infer(&seg).to_string(),
    };

    let min = &attrs.min;
    let max = &attrs.max;
    let bound = |b: &Option<TokenStream2>| match b {
        Some(e) => quote!(Some(#e)),
        None => quote!(None),
    };

    let ts = match base.as_str() {
        "Int" => {
            let (lo, hi) = (bound(min), bound(max));
            quote!(#root::ParamType::Int { min: #lo, max: #hi })
        }
        "Float" => {
            let (lo, hi) = (bound(min), bound(max));
            quote!(#root::ParamType::Float { min: #lo, max: #hi })
        }
        // The two parameterised kinds carry a name, so they are inferred from
        // the type rather than nameable in an attribute.
        "Id" | "Opaque" => {
            return Err(syn::Error::new_spanned(
                ty,
                format!(
                    "`kind = {base}` carries a name and so cannot be written by hand; \
                     it is inferred from the field's type"
                ),
            ))
        }
        // Not a primitive: either an id (by the `…Id` convention the model
        // uses throughout) or a domain type carried by name.
        "" => match seg.strip_suffix("Id").filter(|s| !s.is_empty()) {
            Some(thing) => quote!(#root::ParamType::Id(#thing)),
            None => quote!(#root::ParamType::Opaque(#seg)),
        },
        other => {
            let id = Ident::new(other, proc_macro2::Span::call_site());
            quote!(#root::ParamType::#id)
        }
    };
    Ok((ts, false))
}

/// The `ParamType` constructor a type name maps to, or `""` when it isn't a
/// primitive — which the caller reads as "an id or a domain type".
fn infer(seg: &str) -> &'static str {
    match seg {
        "bool" => "Bool",
        "String" | "str" => "Text",
        "f32" | "f64" => "Float",
        "usize" => "Index",
        "i8" | "i16" | "i32" | "i64" | "isize" | "u8" | "u16" | "u32" | "u64" => "Int",
        "MusicalTime" => "Ticks",
        _ => "",
    }
}

fn last_segment(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        Type::Reference(r) => last_segment(&r.elem),
        _ => None,
    }
}

/// `Option<T>` / `Vec<T>` → `T`, when the outer name matches.
fn generic_arg<'a>(ty: &'a Type, outer: &str) -> Option<&'a Type> {
    let Type::Path(p) = ty else { return None };
    let seg = p.path.segments.last()?;
    if seg.ident != outer {
        return None;
    }
    let syn::PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    args.args.iter().find_map(|a| match a {
        syn::GenericArgument::Type(t) => Some(t),
        _ => None,
    })
}

// ---------------------------------------------------------------------------
// Naming
// ---------------------------------------------------------------------------

/// `SetGain` → `set-gain`. Runs of capitals stay together (`SetCcBinding` →
/// `set-cc-binding`, `AddMidiClip` → `add-midi-clip`).
fn kebab(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if c.is_uppercase() && i > 0 {
            let prev_lower = chars[i - 1].is_lowercase() || chars[i - 1].is_ascii_digit();
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if prev_lower || (chars[i - 1].is_uppercase() && next_lower) {
                out.push('-');
            }
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// `SetGain` → `Set Gain`, by the same word boundaries.
fn spaced(name: &str) -> String {
    kebab(name)
        .split('-')
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(c) => c.to_uppercase().collect::<String>() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kebab_splits_at_word_boundaries_including_runs_of_capitals() {
        assert_eq!(kebab("SetGain"), "set-gain");
        assert_eq!(kebab("Play"), "play");
        assert_eq!(kebab("AddMidiClip"), "add-midi-clip");
        assert_eq!(kebab("SetCcBinding"), "set-cc-binding");
        assert_eq!(kebab("SetVCA"), "set-vca");
        assert_eq!(kebab("SetVCAMode"), "set-vca-mode");
    }

    #[test]
    fn titles_are_the_same_split_capitalised() {
        assert_eq!(spaced("SetGain"), "Set Gain");
        assert_eq!(spaced("AddMidiClip"), "Add Midi Clip");
        assert_eq!(spaced("Play"), "Play");
    }
}
