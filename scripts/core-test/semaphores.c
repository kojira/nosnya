// Finds named semaphores the core tests leave behind (LMDB makes two per database on
// macOS, which has room for 10000 until it restarts). See scripts/core-test.sh.
//
// As a library put into the tests: writes down every name they make, so that databases
// already deleted count too and those of other apps do not.
// As a program (-DCHECK): prints the names of that list that still exist, removes them
// and fails if there are any.
#include <fcntl.h>
#include <semaphore.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef CHECK

int main(int argc, char **argv) {
	FILE *f = argc == 2 ? fopen(argv[1], "r") : NULL;
	char line[512];
	int made = 0, left = 0;
	if (!f) {
		fprintf(stderr, "no list of semaphores: the tests ran without the library\n");
		return 1;
	}
	while (fgets(line, sizeof line, f)) {
		line[strcspn(line, "\n")] = 0;
		char *test = strchr(line, '\t');
		if (!test) continue;
		*test++ = 0;
		made++;
		sem_t *s = sem_open(line, 0);
		if (s == SEM_FAILED) continue;
		sem_close(s);
		sem_unlink(line);
		left++;
		printf("left behind: %s by %s\n", line, test);
	}
	fclose(f);
	printf("semaphores: %d made, %d left behind\n", made, left);
	return made == 0 || left > 0;
}

#else

#include <pthread.h>
#include <stdarg.h>
#include <unistd.h>

static sem_t *noting_sem_open(const char *name, int flags, ...) {
	if (!(flags & O_CREAT)) return sem_open(name, flags);
	va_list args;
	va_start(args, flags);
	int mode = va_arg(args, int);
	unsigned value = va_arg(args, unsigned);
	va_end(args);
	sem_t *s = sem_open(name, flags, mode, value);
	const char *list = getenv("SEMAPHORE_LIST");
	if (s == SEM_FAILED || !list) return s;
	// the test harness names threads after their test
	char test[64] = "", line[512];
	pthread_getname_np(pthread_self(), test, sizeof test);
	int n = snprintf(line, sizeof line, "%s\t%s %s\n", name, getprogname(), test);
	int fd = open(list, O_WRONLY | O_APPEND | O_CREAT, 0600);
	if (fd < 0 || write(fd, line, n) != n) {
		perror("SEMAPHORE_LIST");
		abort();
	}
	close(fd);
	return s;
}

__attribute__((used, section("__DATA,__interpose"))) static struct {
	const void *replacement, *original;
} interpose = {(const void *)noting_sem_open, (const void *)sem_open};

#endif
