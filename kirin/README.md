# Kuna for Kirin

This is upstream Kuna (github.com/Noelo-Lab/kuna) plus a short series of patches
that Kirin needs. It is a private fork, `tropicaaal/kuna-kirin`. Remotes:
`upstream` is Noelo-Lab, and pushing to it is disabled in this clone; `origin`
is the private fork.

Every change is opt-in behind a flag, option or request field, so default output stays
byte-identical to upstream's. Upstream's parity gates hold the fork to that.
The one exception is a fix to upstream's own behaviour (section 10), which
no flag could sensibly guard.

## Layout of the series

- Branch `kirin-server` is an upstream release tag plus the fork's commits,
  never a merge. (Branch `kirin` holds the older grammar patch for
  `__attribute__((packed))`, which the server replaced.) Each commit is one feature, and its subject starts with `kirin:`.
- `kirin/` holds the fork's tooling and docs. Upstream never touches it, so it
  cannot conflict.
- New code goes in new files named `kirin_*`. Upstream files get only small
  hooks that call into those files. Every hook is marked with a `(kirin)`
  comment and listed below.
- `kirin/PATCHLEVEL` counts releases of the series. Bump it when the fork's
  behaviour changes. The binary reports `<upstream>-kirin.<PATCHLEVEL>` (see
  `kirin/version.sh`), and Kirin pins that exact string.

## Moving to a new upstream release

```sh
kirin/rebase.sh latest      # or a tag: kirin/rebase.sh v1.1012
kirin/check.sh              # upstream's four gates + lint + the fork's tests
kirin/build.sh ~/Projects/kirin/runtime/kuna/kuna
```

`rebase.sh` keeps the old series as branch `kirin-on-<old tag>` and prints
`git range-diff` so you can review how each patch moved. rerere is on, so a
conflict you resolve once is replayed automatically next time. After
installing the binary, update Kirin's `TESTED_VERSION` and run Kirin's live
tests against it.

When a hook conflicts, the usual cause is upstream editing the lines around it.
Reapply the hook as described in the inventory, beside whatever upstream
changed. A *silent* break is more likely than a conflict: upstream adds a new
path that bypasses a hook, such as a new place that prints field names. The
fork's tests are written to catch those, so read their failures first.

## Hook inventory

### 1. Token map in `decompile --json` (`--tokens`)

`kuna decompile BIN F --json --tokens` adds `tokens` and `tokens_error` to each
function record. This is the token source map that the WASM inspect view
already gets (`kuna_console::inspect::FuncDetail`). The map is verified against
`code`; when it can't be verified, `tokens` is empty and `tokens_error` says
why.

Each token has `line` (1-based), `col` and `len` (UTF-16 units), `kind`
(syntax, variable, op, funcname, type, field, comment, label or value) and
`text`. When known, it also has:

- `address`: the instruction it stands for;
- `callee`: the called function's entry;
- `var`: an index into `variables`;
- `decl`: local, param, return or function;
- `type`: the type's name, or, for a field, the name of the type that owns it;
- `field`: a field's ident, meaning the byte offset in a structure or the member
  ordinal in a union;
- `global`: the address of the global data it names;
- `split` (PATCHLEVEL 8): for a variable token whose variable holds values of
  more than one merge group, the split that separates its value (see 5).
- `facet` (PATCHLEVEL 9): for a field token of a union, the edge whose field
  can be forced, with the union's name and its fields' names (see 6).
- `constant` (PATCHLEVEL 10): for a token printing an integer constant (a
  number, or an equate's names), the instruction that reads it (`address`),
  its `value` (hexadecimal text) and `size`, which a `format` directive names
  it by (see 7).
- `call` (PATCHLEVEL 11): on every token of a call expression, the call
  instruction (`address`) and the C `prototype` the call is decompiled
  against, which upstream's `callproto` directive overrides (see 8).

Error records have no token keys. The map is captured in-process; `--jobs`
workers do not carry it.

| File | Hook |
|---|---|
| `kuna-cli/src/kirin_tokens.rs` (new) | the JSON keys |
| `kuna-cli/src/main.rs` | `mod kirin_tokens;` |
| `kuna-cli/src/decompile.rs` | `"--tokens"` arm in `main`'s flag loop: forwarded, needs `--json` (`record_flag`) |
| `kuna-cli/src/decompile_all.rs` | `Args::tokens` (field, `serial()`, parser `let`/arm/literal), `want_tokens: args.tokens` in `decompile_entries`, `kirin_tokens::fields` in `function_json` |
| `kuna-decomp/src/p9_emit/kirin_fieldowner.rs` (new) | the owner table |
| `kuna-decomp/src/p9_emit/mod.rs` | `pub mod kirin_fieldowner;` |
| `kuna-decomp/src/p9_emit/printc.rs` | `PrintC::kirin_owners` (field and `new()`); `record(true/false)` around `doc_function_tokens`; `markup_for_atom` reads `AtomData::Ct`; each field `Atom::field` passes `self.kirin_owners.mark(&parent)` instead of `0`: the struct-truncation site, the union-field site, the `field_0x` member site, and `PartialEntry::Member`'s third value (both pushes, plus the emit loop) |
| `kuna-decomp/src/p9_emit/prettyprint.rs` | `EmitToken::field_ident` (field, `None` in `TokenCapture::push`, set in `EmitMarkup::tag_field`) |
| `kuna-decomp/src/p9_emit/kuna_srcmap.rs` (+ tests) | `CodeToken::field_ident`, copied in `resolve` |

The owners of bit-field tokens are not recorded yet (`push_bitfield_atom`
passes `0`).

Test: `kuna-cli/tests/kirin_tokens_cli.rs`.

### 2. Caller types before debug info (`--types-first`)

`kuna decompile … --types-first --assert 'typedef …'` parses the `typedef`
directives into the fresh architecture's type table just before the load-time
analysis passes. The DWARF builder already reuses a complete aggregate, or an
enum of the same width, that holds a name, so every prototype, global and local
it builds names the caller's type. Without the flag, the same directive is
rejected ("Cannot redefine a completed record") whenever the debug info defines
that name. Each directive's outcome is still reported in `assertions[]`, from
the early parse. Prototype, `data` and local `type`/`name` directives already
outrank debug info, so they need no change.

Limits:

- The caller's type must use the name debug info gives it. A renamed type
  coexists with the debug-info one instead of replacing it.
- A debug-info enum whose width differs from the caller's leaves the name to the
  caller and gets no type of its own.

| File | Hook |
|---|---|
| `kuna-console/src/kirin_typesfirst.rs` (new) | stage / apply / outcome |
| `kuna-console/src/lib.rs` | `pub mod kirin_typesfirst;` |
| `kuna-console/src/engine.rs` | `kirin_typesfirst::apply(sleigh.base().unwrap())` right before `run_default_analyses_per_pass` (the only call) |
| `kuna-console/src/assertions.rs` | `Body::Typedef` arm of `apply_one_program_scoped` returns `kirin_typesfirst::outcome` when there is one |
| `kuna-cli/src/decompile_all.rs` | `Args::types_first` (same places as `tokens`), `kirin_typesfirst::stage` before the bootstrap in `load_program_with_rust_profiles` |
| `kuna-cli/src/decompile.rs` | `"--types-first"` arm, like `--tokens` |

Test: `kuna-cli/tests/kirin_typesfirst_cli.rs` (the vendored `dwarfstructs_x86_64` fixture).

### 3. Resident engine (`kuna serve`)

`kuna serve BIN [decompile-all load flags]` keeps one program loaded and answers
requests on stdin and stdout, one JSON object per line. Answer lines start with
`kirin-serve ` and echo their request's `id`.

- `load {types, memory}` must come first. `types` holds C `declarations` (enums,
  forward declarations) and `records` given as exact layouts: `name`, `union`,
  `size`, `align`, `fields` (`name`, `ty` a C declarator of `_`, `offset`) and
  `bits` (unit `offset`/`size`, `lsb`, `width`). Records are installed verbatim
  with `set_fields_struct_raw` / `set_fields_union_raw`, the entry points the
  DWARF builder uses, just before the load-time passes (the same point as
  `--types-first`). So packed, padded and misaligned layouts need no grammar
  extension. The answer lists the types refused (`types`). `memory` is the
  allowance each request may allocate (Linux `RLIMIT_DATA` above the
  server's data segment).
- `decompile {address, program, assertions, language}` answers with
  `decompile-all --json`'s document for one function. `program` takes
  `prototype` and `data` directives; `assertions` takes function-scoped ones.
- `identify {functions, flirt, fid, lanes}` names library functions at the
  caller's function starts. `functions` lists `{address, name?}`; a name is
  one the caller already has, so it is never renamed and FLIRT's reference
  checks read it. The request builds the Listing the load-time passes build
  (`Listing::build_with_meta_planned_without_image`, partition only), seeded
  with those starts instead of the engine's discovery, and runs the passes'
  own matchers over it: `flirt::match_all` with reference sites over the
  `.sig` files in `flirt`, and `fid::fingerprint_function` looked up in each
  `.fid` database in `fid`, taking a name when its bucket holds one. The
  answer lists `names` (`address`, `name`, `by`: `flirt` or `fid`, `file`:
  the signature file or database that matched, and for FLIRT `library`, the
  `.sig` header's library name when it has one; the matcher answers names
  only, so a FLIRT name's file is the first loaded one declaring it; FLIRT's
  mangled names are demangled by `demangle::demangle_name`, as the engine
  names a program's own symbols; each
  database answers on its own, so the caller arbitrates) and what became of
  each file (`signatures`, `fid_databases`). `lanes` sets the walk's decode
  lanes (`KUNA_DECODE_JOBS`, in the request's own process). No matcher is
  changed and no `--option` is needed, so raw images, objects and functions
  the caller found later are matched the same way.
- `signature-records {functions, lanes}` (PATCHLEVEL 6) is `identify`'s
  reverse: for each `{address, name}` it answers `records` with the
  function-ID quad (`fid::fingerprint_function` over the same Listing, so a
  database built from it names the same functions back) and a FLIRT pattern
  (hex, `..` for a variable byte) over the contiguous code from the start. A
  linked image has no relocations, so the pattern leaves variable the
  operand bytes that encode an address, as IDA's idb2pat does: a branch or
  call target outside the function, and scalars landing in mapped memory
  outside it, directly or relative to the instruction's end. A function too
  short to hash has no quad; one with fewer than `MIN_FIXED` fixed leading
  bytes has no pattern.
- `write-signatures {records, flirt?, fid?, library}` writes those records
  (from any number of `signature-records` answers: 32-bit ARM asks one server
  per instruction set) to a `.fid` (`FidDb::serialize`, the program's
  language and compiler spec) and a `.sig` (`kuna_flirtsig::build_sig`, the
  program's architecture and format, `library` in its header). The answer
  counts `fid_records` and `flirt_modules` and lists `collisions`, the names
  the `.sig` could not tell apart and left out.
- `cancel {id}` kills that request.

A decompile leaves state behind (a callee's prototype, interned types), so on
Unix every request runs in a forked child on a copy-on-write copy of the loaded
program. The copy is discarded with the child. Answers match a fresh `kuna
decompile`, requests run in parallel, and a crash or allocation failure loses
only that request. Elsewhere requests run one at a time in the server itself.

| File | Hook |
|---|---|
| `kuna-cli/src/kirin_serve.rs`, `kirin_serve/layouts.rs`, `kirin_serve/identify.rs`, `kirin_serve/export.rs` (new) | the server, the layout installer and the signature requests |
| `kuna-cli/src/main.rs` | `mod kirin_serve;` and the `("serve", kirin_serve::run)` row in `COMMANDS` |
| `kuna-cli/Cargo.toml` | `libc` for Unix (fork, poll, rlimit); `flirt-sig` (already a `kuna-analysis` dependency) for `identify` |
| `kuna-console/src/kirin_typesfirst.rs` | `stage_installer`, run by `apply` after the staged declarations (no new hook in upstream files) |

Test: `kuna-cli/tests/kirin_serve_cli.rs`.

### 4. Lifting past undecodable bytes (`raw-pcode --past-undecodable`, PATCHLEVEL 7)

`kuna raw-pcode BIN START-END --past-undecodable` does not stop at the first
code unit that does not lift: it records it and goes on at the next unit, to
the end of the window. The JSON document gains `skipped` (`address`,
`address_hex`, `message` per unit, in order); the text listing gains a
`# skipped` line at each. Rows are still exactly what the engine lifts at
their own addresses (a row after a skip may be misaligned, as any walk from
there would be), and a lift that would cross the window still ends the
walk. `--follow` ignores the flag.

Kirin follows control flow over linear windows. MSVC places a function's jump
tables in `.text` after its code, so a plain walk stops before every later
function in the window, and each cost Kirin an engine run (load and all) of
its own. With the flag one run holds them, and Kirin answers flow resuming
past a stop from it (`Window::serve` in Kirin's `decode.rs`).

| File | Hook |
|---|---|
| `kuna-cli/src/disassemble/raw_pcode/kirin_pastbad.rs` (new) | flag, skip, JSON member |
| `kuna-cli/src/disassemble/raw_pcode.rs` | `mod kirin_pastbad;`; `kirin_pastbad::take(argv)` before `parse_args_for` in `run`; `kirin_pastbad::skip` in `render`'s `Err` arm before `failure = Some(..)`; `doc.extend(kirin_pastbad::json())` after the `error` member |

Test: `kuna-cli/tests/kirin_pastbad_cli.rs`.

### 5. Splitting a merged variable (`split`, PATCHLEVEL 8)

Ghidra's "Split Out As New Variable". The merge pass joins values that share
storage into one variable when their lives do not overlap, and each value
keeps the merge group it was given; a variable whose values carry more than
one group was merged by choice. `--tokens` gives each token of such a
variable a `split`: `address`, `hash` (hexadecimal text) and `size`, the
data-flow hash of one value of the token's group and the address it is
anchored at, as Ghidra stores a split. Every token of a group names the same
split, anchored at the group's earliest value whose hash leads back to it: a
later value, such as a call's output, may not exist yet when the next
decompile maps the Symbol, and the merge would go on without it.

`kuna serve`'s `decompile` takes `splits`, a list of those objects. Each
becomes an unnamed dynamic Symbol over its value, isolated without a type or
name lock, seeded before the first decompile pass: the merge pass leaves the
group as a variable of its own, the naming pass numbers it and inference
types it, and the request's `name` and `type` directives already read the
split output. Splits do not depend on names or on each other's order. The
answer gains `splits`, per split whether its value ended up in a variable of
its own (`false` when the hash finds nothing, or the merge pass joined it to
other values anyway).

The scope drops unlocked Symbols when an analysis restarts. A split's Symbol
is kept like a locked one, recognised by the staged hash it is mapped over,
so no other unlocked Symbol is kept.

| File | Hook |
|---|---|
| `kuna-console/src/kirin_split.rs` (new) | staging, seeds, outcomes, the token keys |
| `kuna-console/src/lib.rs` | `pub mod kirin_split;` |
| `kuna-console/src/project.rs` | `kirin_split::seeds(prog)` as the first `decompile_one`'s `dynamic_symbols`; `kirin_split::record` at the top of the `Ok(mut fd)` arm; `FuncDetail::resolve` takes `&mut fd` |
| `kuna-console/src/inspect.rs` | `FuncDetail::kirin_splits`, filled by `kirin_split::tokens` in `resolve` (which takes `&mut Funcdata`, as hashing does) |
| `kuna-decomp/src/p9_emit/kuna_srcmap.rs` (+ tests) | `CodeToken::varref`, copied from a variable token's `EmitToken::varref` in `resolve` |
| `kuna-decomp/src/p0_knowledge/kirin_splitsymbol.rs` (new) | the staged hashes, `Database::is_kirin_split` |
| `kuna-decomp/src/p0_knowledge/mod.rs` | `pub mod kirin_splitsymbol;` |
| `kuna-decomp/src/p0_knowledge/database.rs` | `is_kirin_split` keeps the Symbol in `clear_unlocked_category_negative` and `clear_unlocked` |
| `kuna-cli/src/kirin_serve.rs` | `splits` on `decompile`, staged around `decompile_entries`; the `splits` answer |
| `kuna-cli/src/kirin_tokens.rs` | the `split` key |

Test: `kuna-cli/tests/kirin_serve_cli.rs` (`a_split_separates_one_value_of_a_merged_variable`).

### 6. Forcing a union field (`facet`, PATCHLEVEL 9)

Ghidra's "Force Union Field". Where code reads a union, the cast pass picks a
field for each data-flow edge (an op and one of its slots). `--tokens` gives
each field token of a union a `facet`: `address` and `hash` (hexadecimal
text), the edge's data-flow hash with the slot encoded in it and the address
it is anchored at, as Ghidra stores a facet, plus `union` and `fields` (the
union's field names in order).

`kuna serve`'s `decompile` takes `facets`: `{address, hash, union, field}`,
`field` an index into the union's fields. Each becomes a `UnionFacetSymbol`
(what `map unionfacet` makes), seeded before the first pass with the splits;
its locked resolution is what the cast pass reads. The answer gains
`facets`, per facet whether its field is the one read there.

A pointer to a union resolves on the edge that reads it, and the cast pass
then inserts a `PTRSUB(p, #0)` carrying the field. That op does not exist when
facets are mapped, and the edge it feeds then reads it instead of the pointer,
so neither hashes then as it does in the final code. `insertPtrsubZero`
therefore notes each edge's hash from before the insertion, and the token's
facet names that one. Hashing costs a little on every decompile; the output
is unchanged.

`applyUnionFacet` checked whether the edge already held the field before
widening the union to the pointer the Varnode carries. The early mapping sees
the Varnode untyped and resolves the plain union's edge, so the late mapping
never resolved the pointer's. The check now runs on the widened edge.

| File | Hook |
|---|---|
| `kuna-console/src/kirin_unionfacet.rs` (new) | staging, seeds, outcomes, the token keys |
| `kuna-console/src/lib.rs` | `pub mod kirin_unionfacet;` |
| `kuna-console/src/project.rs` | `kirin_unionfacet::seeds(prog)` joins the split seeds; `kirin_unionfacet::record` beside `kirin_split::record` |
| `kuna-console/src/inspect.rs` | `FuncDetail::kirin_facets`, filled by `kirin_unionfacet::tokens` in `resolve` |
| `kuna-decomp/src/p9_emit/kuna_srcmap.rs` (+ tests) | `CodeToken::opref`, copied from a field token's `EmitToken::opref` in `resolve` |
| `kuna-decomp/src/p5_types/kirin_unionfacet.rs` (new, a child of `unionresolve`) | `Funcdata::kirin_union_edges`, the noted PTRSUB edges, `edge_hash` |
| `kuna-decomp/src/p5_types/unionresolve.rs` | `#[path] pub mod kirin_unionfacet;` |
| `kuna-decomp/src/p9_emit/coreaction_casts.rs` | `cast_insert_ptrsub_zero` hashes the edge first and notes the PTRSUB after |
| `kuna-decomp/src/p5_types/funcdata_union.rs` | `apply_union_facet` checks for an existing resolution on the widened edge |
| `kuna-cli/src/kirin_serve.rs` | `facets` on `decompile`, staged around `decompile_entries`; the `facets` answer |
| `kuna-cli/src/kirin_tokens.rs` | the `facet` key |

Fixture: `tests/fixtures/kirin-union-facet`. Test:
`kuna-cli/tests/kirin_serve_cli.rs` (`a_facet_forces_the_union_field_an_edge_reads`).

### 7. Constants: their reader, and equate names (`constant`, `equate:`, PATCHLEVEL 10)

Binary Ninja's "Display As", including its Enumeration. Upstream's `format
<addr> <format> [<value>]` directive already prints the constant that the
instruction at `<addr>` reads (and that holds `<value>`) as hex, dec, oct, bin
or char, through an equate Symbol anchored by the constant's data-flow hash.

`--tokens` names that constant on its tokens: `constant` gives `address`,
`value` and `size`. Upstream pushes an integer constant as a plain syntax
atom, so its markup has neither op nor Varnode. The integer path now pushes
it with its Varnode, and a markup emitter tags it as a variable in the
constant's colour, as Ghidra's `push_integer` does. The plain text is
unchanged.

The format word may also be `equate:<names>`: no display format, and the
equate Symbol is named `<names>`, one identifier, several joined by `|`, or
those after `~` (`READ|WRITE`, `~EXEC`). Ghidra's `pushEquate` was not
ported, so the printer now prints such a constant as those names: each a
token in the constant's colour, with `|` and `~` as operators in the output
language's spelling (Rust `!`, Go `^`, as upstream's enum printing maps
them). The caller chooses the names for the value; the engine does not check
them against a type.

The word may also be `char:ascii`: the constant prints as an ASCII
character literal that is valid source in the output language, C's `'A'`
and Go's `'A'` at any width, Rust's `b'A'` only for a one-byte constant
(it is a `u8`). The value must be printable ASCII or NUL, tab, line feed or
carriage return, and the directive is rejected otherwise. Upstream's `char`
prints `L'A'` for anything wider than a byte, and `b'A'` in Rust at any
width, neither of which is always valid.

Go prints a constant it converts to another integer type itself
(`kuna_langgo`), as plain text, so neither upstream's formats nor equates
reached it; it now goes through the same path.

| File | Hook |
|---|---|
| `kuna-console/src/kirin_equate.rs` (new, a child of `kuna_constformat`) | `equate:` words, naming the Symbol, the `constant` token key |
| `kuna-console/src/kuna_constformat.rs` | `#[path] pub mod kirin_equate;`; `format_code` takes `equate:` and `char:ascii` words as format 0; `apply` checks a literal exists, then names the Symbol; `holds` checks the name |
| `kuna-console/src/inspect.rs` | `FuncDetail::kirin_constants`, filled by `kirin_equate::tokens` in `resolve` |
| `kuna-console/src/kirin_split.rs` | constant Varnodes are not split candidates |
| `kuna-decomp/src/p9_emit/kirin_equate.rs` (new, a child of `printc`) | printing an equate's names or character literal; `kirin_push_constant`; `kirin_push_converted` |
| `kuna-decomp/src/p9_emit/kuna_langgo.rs` | a converted constant goes through `kirin_push_converted` |
| `kuna-decomp/src/p9_emit/printc.rs` | `#[path] pub mod kirin_equate;`; the integer path prints an equate's names, else pushes the constant with its Varnode; `emit_atom` tags such an atom as a variable when emitting markup |
| `kuna-decomp/src/p9_emit/kuna_srcmap.rs` | `CodeToken::varref` and `opref` are kept for value tokens too |
| `kuna-cli/src/kirin_tokens.rs` | the `constant` key |

Fixture: `tests/fixtures/kirin-equate`. Test: `kuna-cli/tests/kirin_serve_cli.rs`
(`constants_name_their_reader_and_take_formats_and_equate_names`).

### 8. Call sites: their instruction and prototype (`call`, PATCHLEVEL 11)

Ghidra's "Override Signature", Binary Ninja's "Override Call Type". Upstream
already overrides one call's prototype with `callproto <callsite>
<declaration>`; a caller needs to know which tokens belong to a call and what
the call reads as now. `--tokens` gives each token of a call expression (the
callee's name, `*fp`, the arguments, the commas) a `call`: the instruction's
address and the prototype as C, through the printer's C type speller. A
locked prototype (the callee's, or an override) is printed as it is; an
unlocked one says less than the call, so the call's own arguments and result
are printed instead (`unsigned int logf_(unsigned long, int, int)`). An
indirect call is named `call`.

The source map now keeps every token's op (`opref`), not only field and
value tokens', so the union facet and constant collectors check the token's
kind.

| File | Hook |
|---|---|
| `kuna-decomp/src/p9_emit/kirin_callsite.rs` (new, a child of `printc`) | a call's prototype as C |
| `kuna-decomp/src/p9_emit/printc.rs` | `#[path] pub mod kirin_callsite;` |
| `kuna-decomp/src/p9_emit/kuna_srcmap.rs` | `CodeToken::opref` is kept for every token |
| `kuna-console/src/kirin_callsite.rs` (new) | the calls of a function's tokens |
| `kuna-console/src/lib.rs` | `pub mod kirin_callsite;` |
| `kuna-console/src/inspect.rs` | `FuncDetail::kirin_calls`, filled in `resolve` |
| `kuna-console/src/kirin_unionfacet.rs`, `kirin_equate.rs` | only field and value tokens |
| `kuna-cli/src/kirin_tokens.rs` | the `call` key |

Fixture: `tests/fixtures/kirin-callsite`. Test: `kuna-cli/tests/kirin_serve_cli.rs`
(`calls_name_their_instruction_and_prototype_which_callproto_overrides`).

### 9. Decoding on a loaded program (`kuna serve --decode`, PATCHLEVEL 12)

`raw-pcode` and `disassemble` load their program on every run, and a caller
reading a program window by window (Kirin's background decoding) pays that
load, and a process start, for every 4-64 KiB of code. `kuna serve --decode`
keeps programs loaded and answers `run {argv, memory?}` requests, `argv`
being a command (`raw-pcode` or `disassemble`) and its arguments as the CLI
takes them.

The server loads what the run would load, as `load_target` chooses between
the windowed load and the full one (both when the windowed answer would not
be final), keeping four programs (32-bit ARM asks for each instruction set).
It then forks a child that runs the command unchanged through `main`'s
argument handling, with stdout and stderr captured in temporary files. In
the child, `load_target` takes the held program in place of loading it,
only when its key (binary, options after the mode preset, declared
functions, slice, target, sleighpath, ISA, JSON) is the one the run would
load; anything else loads as usual. A lift can leave decoding context in
the program, and the child's copy is discarded, so answers are a fresh
process's. Raw-image loads (`--raw-image`) and `--image`/`--member` runs
are not preloaded.

The answer line holds `status` (the exit status), `stdout` and `stderr`
(byte lengths) and `peak` (the child's peak resident bytes, shared pages
included); the captured output and diagnostics follow it, then a newline.
Without `fork` (Windows) a `run` request is refused.

| File | Hook |
|---|---|
| `kuna-cli/src/kirin_serve/decode.rs` (new) | the `run` request's child: capture and dispatch |
| `kuna-cli/src/disassemble/kirin_preload.rs` (new) | the held programs, `prepare` and `take` |
| `kuna-cli/src/disassemble.rs` | `pub(crate) mod kirin_preload;` and `kirin_preload::take` at the top of `load_target` |
| `kuna-cli/src/kirin_serve.rs` | `--decode`, the `Run` request, answers with a payload (`spawn_with_payload`, `emit_bytes`) |

Test: `kuna-cli/tests/kirin_decode_cli.rs` (Unix).

### 10. Rust v0 names in Mach-O (PATCHLEVEL 13; changes default output)

Mach-O prefixes every symbol with an underscore, so rustc's v0 names read
`__R…` there. The demangler's prefix gate (`skip`) admitted `_R…` and the
Itanium `__Z…`, but not `__R…`, so every v0 Rust name in a Mach-O binary
stayed mangled (`__RNvNtCs…_4core9panicking9panic_fmt` for
`core::panicking::panic_fmt`), in function names and decompiler output
alike. The gate now also admits a `__R…` name that `rustc_demangle` parses;
the rest of the path already read both spellings. This is a bug fix to
upstream's default output, not an option: report it upstream, and drop the
patch once upstream has it.

| File | Hook |
|---|---|
| `kuna-analysis/src/analyzers/demangle/kirin_macho_rust.rs` (new) | `is_v0` and its tests |
| `kuna-analysis/src/analyzers/demangle/mod.rs` | `mod kirin_macho_rust;` and the `kirin_macho_rust::is_v0` arm in `skip` |

Test: `kuna-analysis` lib tests `kirin_macho_rust`.

### 11. Demangling names (`kuna demangle`, PATCHLEVEL 14)

Kirin reads a container's imports and exports itself, so their names are the
linker's (`__ZNSt3__14coutE`), while the engine's function names are
demangled (`std::__1::cout`). `kuna demangle` gives any name the engine's
spelling without loading a program: one name per line on stdin, and on
stdout one JSON array holding, in order, each name as
`demangle::demangle_name` prints it (C++ Itanium and MSVC, Rust legacy and
v0, Swift; name-only), or `null` where the name is not mangled or does not
demangle. Default output is unchanged.

| File | Hook |
|---|---|
| `kuna-cli/src/kirin_demangle.rs` (new) | the command and its test |
| `kuna-cli/src/main.rs` | `mod kirin_demangle;` and the `("demangle", kirin_demangle::run)` row in `COMMANDS` |

Test: `kuna-cli` bin tests `kirin_demangle`.

### 12. A format on an index `castarith` makes (PATCHLEVEL 15)

`kuna_castarith` turns `INT_ADD(p, #0x34)` into `PTRADD(p, #0xd, #4)`
inside `ActionSetCasts`, with a new constant for the index, after the last
`ActionDynamicSymbols`. A `format` on the printed index (`((int *)p)[0xd]`,
whose token names it) anchored its equate to that new constant's data-flow
hash, which the next decompile never finds, since dynamic Symbols are bound
while the byte offset is still there: every such format was refused as not
found again. The rewrite now records, per index it makes, the hash of the
offset it replaced; `build_dynamic_symbol` anchors a Symbol on such an index
there, and the equate the next decompile binds to the offset moves to the
index as it is made. The format applies to the index as printed (`[13]`,
`[0b00001101]`, an equate's names). Indices Ghidra's own rules make earlier
were never affected.

| File | Hook |
|---|---|
| `kuna-decomp/src/p9_emit/kirin_indexequate.rs` (new) | `Origins`, `replaced`, `origin` |
| `kuna-decomp/src/p9_emit/mod.rs` | `pub mod kirin_indexequate;` |
| `kuna-decomp/src/p9_emit/kuna_castarith.rs` | `kirin_indexequate::replaced` in `apply`, before the inputs are replaced |
| `kuna-decomp/src/substrate/funcdata.rs` | the `kirin_index_origins` field, its initializer and its reset in `clear`; `build_dynamic_symbol` takes `kirin_indexequate::origin` before hashing |

Fixture: `tests/fixtures/kirin-equate` (`pick`). Test:
`kuna-cli/tests/kirin_serve_cli.rs` (`an_array_index_takes_a_format`).

## Releases

`.github/workflows/release.yml` publishes binaries for every platform when
`kirin/PATCHLEVEL` changes on `kirin-server` (or on request from the Actions
tab), tagged `v<upstream>-kirin.<PATCHLEVEL>`, the version `kirin/version.sh`
prints. Its hooks: the trigger (upstream releases nightly and when `VERSION`
changes) and the version step (upstream counts its own release tags). The
version needs the upstream base tag on GitHub, so `rebase.sh --finish` pushes
it. Upstream's Nightly workflow is disabled in the repository's settings, not
in its file.

## Known failures unrelated to the fork

On a machine without MinGW binutils, the `pe32_*` CLI tests and
`narrow_switch_labels` cannot link their samples.
`mapped_array_c::arm_copy_…` and
`stack_float_snapshot::stack_float_snapshots_keep_bits_at_both_point_lanes`
also fail on unmodified v1.1007 here, depending on the local toolchain. Compare
against the base tag before treating these as regressions.
