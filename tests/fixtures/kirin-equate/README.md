# kirin-equate

`equate.so`: `equate.c` built with `cc -O1 -g -shared -fPIC -Wl,--build-id=none`
(GCC, x86-64). `open_it` passes `READ | WRITE`, `100` and `'A'`; `mask` clears
`EXEC`. The decompiler prints them as numbers until a `format` directive
gives one a format or an equate's names (`kirin_serve_cli.rs`).
