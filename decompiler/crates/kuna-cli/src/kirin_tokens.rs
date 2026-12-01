//! (kirin) `--tokens`: a `decompile --json` record's token source map, the one
//! `kuna-wasm`'s inspect document carries (`kuna_console::inspect::FuncDetail`).
//!
//! Every non-blank token of `code` with its place (1-based line, UTF-16 column
//! and length) and what it stands for. The map is verified against `code`
//! before it is reported (`kuna_srcmap::verify`); when it cannot be, `tokens`
//! is empty and `tokens_error` says why, so a consumer never reads a map that
//! does not match the text.

use kuna_console::project::FuncResult;

use crate::jsonfmt::Json;

fn number(value: impl ToString) -> Json {
    Json::Number(value.to_string())
}

/// The record keys `--tokens` adds: `tokens` and `tokens_error`.
pub(crate) fn fields(f: &FuncResult) -> Vec<(String, Json)> {
    let Some(detail) = f.detail.as_deref() else {
        let error = if f.code.is_some() { Json::Str("no token map for this record".into()) } else { Json::Null };
        return vec![("tokens".into(), Json::Array(Vec::new())), ("tokens_error".into(), error)];
    };
    let tokens = detail.tokens.iter().enumerate().map(|(i, t)| {
        let mut o = vec![
            ("line".into(), number(t.line)),
            ("col".into(), number(t.col)),
            ("len".into(), number(t.len)),
            ("kind".into(), Json::Str(t.kind.name().into())),
            ("text".into(), Json::Str(t.text.clone())),
        ];
        let mut put = |key: &str, value: Json| o.push((key.into(), value));
        if let Some(a) = t.address {
            put("address", number(a));
        }
        if let Some(c) = t.callee {
            put("callee", number(c));
        }
        if let Some(v) = t.var {
            put("var", number(v));
        }
        if let Some(d) = t.decl {
            put("decl", Json::Str(d.into()));
        }
        if let Some(ty) = &t.type_text {
            put("type", Json::Str(ty.clone()));
        }
        if let Some(ident) = t.field_ident {
            put("field", number(ident));
        }
        if let Some(global) = detail.token_globals.get(i).copied().flatten().and_then(|g| detail.globals.get(g)) {
            put("global", number(global.address));
        }
        if let Some(split) = detail.kirin_splits.get(i).copied().flatten() {
            put(
                "split",
                Json::Object(vec![
                    ("address".into(), number(split.address)),
                    ("hash".into(), Json::Str(format!("0x{:x}", split.hash))),
                    ("size".into(), number(split.size)),
                ]),
            );
        }
        if let Some(constant) = detail.kirin_constants.get(i).copied().flatten() {
            put(
                "constant",
                Json::Object(vec![
                    ("address".into(), number(constant.address)),
                    ("value".into(), Json::Str(format!("0x{:x}", constant.value))),
                    ("size".into(), number(constant.size)),
                ]),
            );
        }
        if let Some(call) = detail.kirin_calls.get(i).cloned().flatten() {
            put(
                "call",
                Json::Object(vec![
                    ("address".into(), number(call.address)),
                    ("prototype".into(), Json::Str(call.prototype)),
                ]),
            );
        }
        if let Some(facet) = detail.kirin_facets.get(i).cloned().flatten() {
            put(
                "facet",
                Json::Object(vec![
                    ("address".into(), number(facet.address)),
                    ("hash".into(), Json::Str(format!("0x{:x}", facet.hash))),
                    ("union".into(), Json::Str(facet.union)),
                    ("fields".into(), Json::Array(facet.fields.into_iter().map(Json::Str).collect())),
                ]),
            );
        }
        Json::Object(o)
    });
    vec![
        ("tokens".into(), Json::Array(tokens.collect())),
        ("tokens_error".into(), detail.tokens_error.clone().map_or(Json::Null, Json::Str)),
    ]
}
