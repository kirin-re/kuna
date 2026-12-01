# kirin-union-facet

`facet.so`: `facet.c` built with `cc -O1 -g -shared -fPIC -Wl,--build-id=none`
(GCC, x86-64). `put` stores through `b->v.u`, which the decompiler prints as
`(b->v).i` until the field is forced (`kirin_serve_cli.rs`).
