enum mode { READ = 1, WRITE = 2, EXEC = 4 };
extern int sys(int, int);
int open_it(int fd) { return sys(fd, READ | WRITE) + sys(fd, 100) + sys(fd, 'A'); }
int mask(int x) { return x & ~EXEC; }
int pick(void *p) { return ((int *)p)[3] + ((int *)p)[13]; }
