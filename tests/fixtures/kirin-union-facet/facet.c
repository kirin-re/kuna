union val { int i; float f; unsigned int u; };
struct box { int tag; union val v; };
float getf(struct box *b) { return b->v.f * 2.0f; }
int geti(struct box *b) { return b->v.i + b->tag; }
void put(struct box *b, int x) { b->v.u = x; b->tag = 1; }
