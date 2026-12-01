#include <stdarg.h>
extern int logf_(const char *fmt, ...);
typedef long (*handler)(void *);
long dispatch(handler *table, int i, void *arg) { return table[i](arg); }
int report(int a, int b) { return logf_("x", a, b); }
