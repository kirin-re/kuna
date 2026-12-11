# Kuna for Kirin

This repository is upstream Kuna (github.com/Noelo-Lab/kuna) plus a short series
of patches that Kirin's engine needs. Kirin's engine (`packages/kirin-engine` in
the Kirin repository) depends on it through git and owns everything that does not
have to live inside Kuna's crates: its protocol, the token extras it reads from
decompiles, signatures, load facts and memory maps.

Keep the series small. Every line here is rebased onto each upstream release,
so a feature goes into Kirin's engine unless it needs crate-private Kuna code.

Remotes in a working clone:

- `origin` is github.com/kirin-re/kuna.
- `upstream` is Noelo-Lab. Push to it is disabled (`git remote set-url --push upstream DISABLED`).

## Layout of the series

- Branch `kirin` is an upstream release tag plus the fork's commits, never a merge.
- Each commit is one feature. Its subject starts with `kirin:`.
- New code goes in new files named `kirin_*` (or the crate `kirin-specs`). Upstream
  files get only small hooks that call into them, each marked with a `(kirin)`
  comment. `kirin/hooks.sh` lists every hook.
- A `kirin_*` file that needs private items of an upstream module is declared as
  that module's child (`engine/kirin_program.rs`, `raw_pcode/kirin_code.rs`), so
  upstream items need no wider visibility.
- `kirin/` holds this tooling. Upstream never touches it, so it cannot conflict.
- Every published state of `kirin` is tagged `kirin-<upstream tag>.<n>`, such as
  `kirin-v1.1016.1`. Kirin's `packages/kirin-engine/Cargo.toml` pins one of these
  tags. A rebase rewrites the branch, and the tag keeps the old commits fetchable
  for older Kirin revisions.

## The patches

Listed in series order. The `(kirin)` hooks of each are in the files named.

1. **kuna-cli is also a library.** `kuna-cli/Cargo.toml` adds `[lib] kuna_cli`
   rooted at `src/main.rs`, sets `autobins = false`, and moves the `kuna` binary to
   `src/bin/kuna.rs`. `main` becomes `pub fn main`.
2. **Field owners in the token source map.** `kuna-decomp/src/p9_emit`:
   `kirin_fieldowner.rs` (new), hooks in `printc.rs`, `prettyprint.rs`,
   `kuna_srcmap.rs` and its tests. A field token's `field_ident` names the field
   (byte offset in a structure, ordinal in a union) and its `type` the owning type.
3. **Splits.** Ghidra's "Split Out As New Variable". `kuna-decomp/src/p0_knowledge`:
   `kirin_splitsymbol.rs` (new), hooks in `database.rs` and `mod.rs`, plus
   `CodeToken::varref` in `kuna_srcmap.rs`. A split's dynamic Symbol survives the
   scope's restarts like a locked one.
4. **Union facets.** Ghidra's "Force Union Field". `kuna-decomp/src/p5_types`:
   `kirin_unionfacet.rs` (new, a child of `unionresolve`), hooks in
   `coreaction_casts.rs` (notes each PTRSUB edge's hash before the insertion) and a
   fix in `funcdata_union.rs` (`apply_union_facet` checks the widened edge). Also
   `CodeToken::opref`.
5. **Formats on array indexes.** `kuna-decomp/src/p9_emit/kirin_indexequate.rs`
   (new), hooks in `kuna_castarith.rs` and `substrate/funcdata.rs`. A `format`
   directive reaches an index that `castarith` rewrote.
6. **Equates.** `format <addr> equate:<names>` names a constant (`READ|WRITE`,
   `~EXEC`) and `char:ascii` prints a valid character literal.
   `kuna-decomp/src/p9_emit/kirin_equate.rs` (new, a child of `printc`) prints
   them, with hooks in `printc.rs` and `kuna_langgo.rs`.
   `kuna-console/src/kirin_equate.rs` (new, a child of `kuna_constformat`) parses
   the words, with hooks in `kuna_constformat.rs`.
7. **Call sites.** `kuna-decomp/src/p9_emit/kirin_callsite.rs` (new), hooks in
   `printc.rs` and `kuna_srcmap.rs`. Each token of a call expression names the
   call instruction and the prototype the call is decompiled against.
8. **Accessors.** `kuna-console/src/engine/kirin_program.rs` (new, a child of
   `engine`) reads a loaded program's discovery entries, object sections and
   object externals. `kuna-analysis/src/loadimage_object/kirin_object.rs` (new, a
   child of `loadimage_object`) keeps the address the relocatable layout gave each
   external symbol, with hooks in `loadimage_object.rs` (the load image's field)
   and `engine.rs` (the loaded program's field). Kirin's engine reports them so
   Kirin needs no copy of the layout. The FLIRT `Image::kirin_from_view` in
   `kuna-analysis/src/analyzers/flirt/mod.rs` builds an image from a loaded view.
9. **Observer.** `kuna-console/src/kirin_observer.rs` (new). An embedding program
    installs a per-thread `Observer` that is called before the load-time passes,
    for dynamic Symbols that seed each decompile, after each decompile, and on
    each verified token map. Hooks in `engine.rs` (`bootstrap_object`) and
    `project.rs` (`decompile_pulled`). Kirin's types, splits, facets, constants
    and call sites are computed through it, in Kirin's engine.
10. **Library interface.** `kuna-cli/src/kirin.rs` (new) wraps the CLI's
    crate-private loader, inventory and decompile driver.
    `kuna-cli/src/disassemble/raw_pcode/kirin_code.rs` (new) keeps one program
    loaded and lifts code windows with the walk of `raw-pcode` itself: the
    hook in `raw_pcode.rs` (`render`) replaces the command's loop with
    `kirin_code::walk`, so an upstream change to the loop conflicts here and
    upstream's `raw-pcode` tests cover what Kirin's engine lifts. Hooks:
    `decompile_all.rs` loads a staged memory map in place of the binary and asks
    for token maps; `main.rs` declares the module. `armember/kirin_members.rs` (new,
    a child of `armember`) lists archive members under the selectors `--member`
    takes. `Load::code_image` loads a program for windows through the same input
    handling, archive members and memory maps included.
11. **Embedded specs.** The crate `kirin-specs` compiles every `.slaspec` under
    `specs/` in its build script and embeds the tree, so a git dependency needs no
    `make specs`. `kuna_cli::kirin::unpack_specs` unpacks it through
    `embedded_specs.rs` (one visibility hook).
12. **Function ID.** `kuna-analysis/src/analyzers/fid/kirin_fid.rs` (new, a
    child of `fid`) fingerprints a function with the flag its extent ends in a
    terminal flow, and chooses the name a database gives a fingerprint, for both
    database formats. Hooks in `fid/mod.rs`: `fingerprint_function`,
    `fingerprint_raw_function` and the name choice in `match_listing` call into
    it, so the FID pass and Kirin's engine share one definition, and an upstream
    change to either conflicts here.

13. **Demangled Thumb names.** Hook in `kuna-analysis/src/loader/arm_markers.rs`
    (`scan_arm_markers`). The Thumb function symbols the ARM pass moves to their
    even entry are demangled as the loader's other function symbols are, so
    decompiled code calls a Thumb function by its demangled name.

14. **Locals in the incoming stack slots.** A fix in
    `kuna-decomp/src/p6_variables/kuna_reglocals.rs` (`frame_object`). A local
    whose stack instance lies outside every reported frame row, such as the
    `argc` slot that `_start` pops into `rsi`, gets a `variables` row, so Kirin
    can rename it.

15. **Reference walk.** `kuna-analysis/src/listing/kirin_xrefwalk.rs` (new)
    reports the rows the reference walk files for each function as it finishes
    it, to a per-thread observer. Two hooks in `listing/xrefs.rs` (`descend`)
    mark where a function's rows start and report them at the end of its body,
    and `listing/mod.rs` declares the module. `kuna_cli::kirin::Load::reference_walk`
    loads and seeds a program as `kuna xrefs` does, object files and memory maps
    alike, so Kirin's engine streams the whole-program reference index while the
    walk runs. The caller can declare memory that the image does not map, such as
    the peripheral registers of an SVD file. A hook in `descend` adds it to the
    mapped ranges, so an access there is a reference.

16. **Parameter tokens.** `kuna-decomp/src/p9_emit/kirin_paramname.rs` (new),
    hooks in `kuna_srcmap.rs` (`resolve`) and `mod.rs`. A parameter row keeps its
    storage name (`param_1`) while the code prints another (`a0`), so the token
    map matches a parameter token against the name its prototype prints. Every
    use of a parameter then names its `variables` row.

17. **A32 compact switch tables.** `listing/kuna_switchtable.rs` folds the byte
    and halfword offset tables GCC emits at `-Os` in ARM state
    (`ldrb r0,[r3,r0]; add pc,pc,r0,lsl #2`), and `kuna_a32switch.rs`
    (`A32Tables::compact_targets`) reads them for the Listing walk. Specified in
    `docs/spec/01-program-prep.md`, with the `a32compact_arm_le32` fixture.

18. **Decompiler output without patching.** In `p9_emit/printc.rs`, a comment
    prints each line of its text on a line of its own, at the comment's indent, as
    upstream Ghidra does. Line mappings and tokens after a multi-line comment then
    count its lines. The print
    option `struct_defs_records_only` leaves out the `structdefs` preamble while
    the types are still reported as records.

Upstream candidates: 2, 3, 4, 5 and 7 are general decompiler features with
Ghidra equivalents, 13, 14 and 16 are bug fixes, and 17 is written upstream-style
on a branch off its upstream tag. The `funcdata_union.rs` change
in 4 goes with 4: upstream checks a facet before widening its type, as Ghidra
does, and only the pre-`PTRSUB` anchor of 4 maps a facet twice.
Each one upstream takes is a commit dropped from this series.

## Moving to a new upstream release

```sh
kirin/rebase.sh latest          # or a tag: kirin/rebase.sh v1.1020
kirin/check.sh --kirin ~/Projects/kirin
kirin/publish.sh                # tags kirin-<tag>.<n> and pushes; needs approval
```

`check.sh --kirin` builds Kirin's engine from this working tree, uncommitted
changes included, through Kirin's `agents/tools/engine --kuna`. No tag has to
exist for it, so a series is tested before `publish.sh` tags it.

`rebase.sh` keeps the old series as branch `kirin-on-<old tag>`, enables rerere so
a resolution is replayed next time, and prints `git range-diff` so you can review
how each patch moved.

When a hook conflicts, the cause is almost always upstream editing the lines
around it. Most conflicts are additive: upstream added a field, a statement or an
import beside the hook. Keep both sides. When upstream rewrote the code a hook
sits in, find the equivalent point in the new code from the patch descriptions
above, and check the feature still works through Kirin's tests.

A silent break is more likely than a conflict:

- Upstream changes the signature of a crate-private item that `kirin.rs` or
  `kirin_code.rs` wraps. That fails to compile in the fork, which is the intended
  signal. Adapt the wrapper and keep its public signature if you can.
- Upstream adds a path that bypasses a hook, such as a new place that prints field
  names or a second decompile driver. The tests in Kirin's engine (`check.sh
  --kirin`) decompile real binaries through the hooks and catch most of these.

After `check.sh` passes, update the tag in Kirin's `packages/kirin-engine/Cargo.toml` (see
Kirin's `agents/docs/engine.md`) and run Kirin's checks.
