//! (kirin) Types a caller states exactly: records as layouts, the rest as C.
//!
//! The C grammar lays a record out by the C rules, so a packed record, a
//! misaligned field or a record padded past its fields cannot be declared in
//! it. Here a record carries its size, alignment and every field's offset (a
//! bit-field its container and bit range), and each field's TYPE is still a C
//! declarator the grammar reads. The layout is installed verbatim with
//! `set_fields_struct_raw`, the entry point Kuna's own DWARF builder uses.
//!
//! Order: every record is declared first (so any declaration may point at
//! one), then the C declarations (enums, typedefs, function types) are parsed,
//! then the records are completed in the order given, which must place a record
//! after those it holds by value.

use std::cell::RefCell;
use std::rc::Rc;

use kuna_base::types::{int4, uint4};
use kuna_console::grammar::{parse_c, parse_type, DataOrg};
use kuna_decomp::architecture::Architecture;
use kuna_decomp::dtype::{flags, Datatype, TypeBitField, TypeField};
use serde::Deserialize;

#[derive(Default, Deserialize)]
pub(crate) struct Types {
    #[serde(default)]
    declarations: Vec<String>,
    #[serde(default)]
    records: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    name: String,
    #[serde(default)]
    union: bool,
    size: int4,
    align: int4,
    #[serde(default)]
    fields: Vec<Field>,
    #[serde(default)]
    bits: Vec<Bits>,
}

/// A field: `ty` is a C declarator of a placeholder name (`struct node *_`).
#[derive(Deserialize)]
struct Field {
    name: String,
    ty: String,
    offset: int4,
}

/// A bit-field: its container (`offset`, `size` bytes) and the bits it holds,
/// counted from the container value's least significant bit.
#[derive(Deserialize)]
struct Bits {
    name: String,
    ty: String,
    offset: int4,
    size: int4,
    lsb: int4,
    width: int4,
}

/// What became of each type: `(name, error)` for those not installed.
pub(crate) type Installed = Rc<RefCell<Option<Vec<(String, String)>>>>;

/// Stage `types` for the next load on this thread.
pub(crate) fn stage(types: Types) -> Installed {
    let installed: Installed = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&installed);
    kuna_console::kirin_typesfirst::stage_installer(Box::new(move |arch| {
        *slot.borrow_mut() = Some(install(arch, types));
    }));
    installed
}

/// The `types` field of the load answer: those refused, or `null` when the
/// load never reached the point where types are installed.
pub(crate) fn report(installed: &Installed) -> String {
    match &*installed.borrow() {
        None => "null".into(),
        Some(refused) => {
            let rows: Vec<serde_json::Value> = refused
                .iter()
                .map(|(name, error)| serde_json::json!({ "name": name, "error": error }))
                .collect();
            serde_json::to_string(&rows).unwrap()
        }
    }
}

fn install(arch: &Architecture, types: Types) -> Vec<(String, String)> {
    let factory = arch.types();
    let (addr_size, word_size) = arch.data_org();
    let org = DataOrg { addr_size, word_size };
    let models: Vec<String> = arch.proto_model_names().map(str::to_string).collect();
    let mut refused = Vec::new();
    let mut shells = Vec::new();
    for record in &types.records {
        match factory.find_by_name(&record.name) {
            Ok(Some(_)) => {
                refused.push((record.name.clone(), "the name is already a type".into()));
                shells.push(None);
            }
            _ => match factory.kuna_declare_record(&record.name, record.union) {
                Ok(shell) => shells.push(Some(shell)),
                Err(e) => {
                    refused.push((record.name.clone(), e.explain().to_string()));
                    shells.push(None);
                }
            },
        }
    }
    for text in &types.declarations {
        let text = text.trim();
        let text = if text.ends_with(';') { text.to_string() } else { format!("{text};") };
        if let Err(e) = parse_c(&text, factory, org, &models, |_, _| Ok(())) {
            refused.push((text, e.explain().to_string()));
        }
    }
    for (record, shell) in types.records.iter().zip(shells) {
        let Some(shell) = shell else { continue };
        if let Err(error) = complete(arch, org, record, &shell) {
            refused.push((record.name.clone(), error));
        }
    }
    refused
}

fn field_type(arch: &Architecture, org: DataOrg, declarator: &str) -> Result<Rc<Datatype>, String> {
    parse_type(declarator, arch.types(), org)
        .map(|(ty, _)| ty)
        .map_err(|e| format!("{declarator}: {}", e.explain()))
}

fn complete(
    arch: &Architecture,
    org: DataOrg,
    record: &Record,
    shell: &Rc<Datatype>,
) -> Result<(), String> {
    let factory = arch.types();
    let mut extra: uint4 = 0;
    let mut fields = Vec::with_capacity(record.fields.len());
    for (index, field) in record.fields.iter().enumerate() {
        let ty = field_type(arch, org, &field.ty)?;
        if ty.is_incomplete() {
            return Err(format!("{} holds an incomplete type by value", field.name));
        }
        if ty.has_bitfields() {
            extra |= flags::has_bitfields;
        }
        let ident = if record.union { index as int4 } else { field.offset };
        let offset = if record.union { 0 } else { field.offset };
        fields.push(TypeField::new(ident, offset, field.name.clone(), ty));
    }
    if record.union {
        if !record.bits.is_empty() {
            return Err("a union's bit-fields are not supported".into());
        }
        return factory
            .set_fields_union_raw(shell, fields, record.size, record.align)
            .map(|_| ())
            .map_err(|e| e.explain().to_string());
    }
    fields.sort_by_key(|f| f.offset);
    let big_endian = factory.is_big_endian();
    let mut bits = Vec::with_capacity(record.bits.len());
    for b in &record.bits {
        bits.push(TypeBitField {
            name: b.name.clone(),
            field_type: field_type(arch, org, &b.ty)?,
            byte_offset: b.offset,
            byte_size: b.size,
            least_sig_bit: b.lsb,
            num_bits: b.width,
            is_big_endian: big_endian,
            ident: 0,
        });
    }
    // Upstream's order: by container, then from the low bit; a big-endian
    // container's run is reversed (`assign_contiguous_bitfields`).
    bits.sort_by_key(|b| (b.byte_offset, b.byte_size, b.least_sig_bit));
    if big_endian {
        let mut start = 0;
        while start < bits.len() {
            let key = (bits[start].byte_offset, bits[start].byte_size);
            let end = (start..bits.len())
                .find(|&i| (bits[i].byte_offset, bits[i].byte_size) != key)
                .unwrap_or(bits.len());
            bits[start..end].reverse();
            start = end;
        }
    }
    for (index, bit) in bits.iter_mut().enumerate() {
        bit.ident = index as int4;
    }
    if !bits.is_empty() {
        extra |= flags::has_bitfields;
    }
    factory
        .set_fields_struct_raw(shell, fields, bits, record.size, record.align, extra)
        .map(|_| ())
        .map_err(|e| e.explain().to_string())
}
