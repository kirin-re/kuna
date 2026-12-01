# kirin-callsite

`callsite.so`: `callsite.c` built with `cc -O1 -g -shared -fPIC -Wl,--build-id=none`
(GCC, x86-64). `dispatch` calls through a function pointer; `report` calls
the variadic external `logf_`, whose prototype the binary does not give.
The token map names each call and its prototype, and a `callproto`
directive overrides it (`kirin_serve_cli.rs`).
