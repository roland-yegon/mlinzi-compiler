/* Mlinzi runtime: every compiled program starts with this file. */
#ifndef MLINZI_RUNTIME_H
#define MLINZI_RUNTIME_H

#include <errno.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MZ static __attribute__((unused))

typedef int64_t mz_int;
typedef double mz_float;
typedef bool mz_bool;
typedef const char *mz_text;

/* ---------- errors ---------- */

MZ void mz_fail(int line, int col, const char *msg) {
    fprintf(stderr, "runtime error at line %d, col %d: %s\n", line, col, msg);
    exit(1);
}

MZ void mz_oom(void) {
    fputs("runtime error: out of memory\n", stderr);
    exit(1);
}

/* ---------- text basics (text is never freed: fine for a small language) ---------- */

MZ mz_text mz_dup(const char *s) {
    size_t n = strlen(s);
    char *p = malloc(n + 1);
    if (!p) mz_oom();
    memcpy(p, s, n + 1);
    return p;
}

MZ mz_text mz_concat(mz_text a, mz_text b) {
    size_t la = strlen(a), lb = strlen(b);
    char *p = malloc(la + lb + 1);
    if (!p) mz_oom();
    memcpy(p, a, la);
    memcpy(p + la, b, lb + 1);
    return p;
}

MZ mz_bool mz_text_eq(mz_text a, mz_text b) { return strcmp(a, b) == 0; }

/* Length in characters, not bytes (UTF-8 continuation bytes don't count). */
MZ mz_int mz_text_len(mz_text s) {
    mz_int n = 0;
    for (; *s; s++)
        if (((unsigned char)*s & 0xC0) != 0x80) n++;
    return n;
}

/* ---------- conversions: str(), int(), float() ---------- */

MZ mz_text mz_str_int(mz_int v) {
    char buf[32];
    snprintf(buf, sizeof buf, "%lld", (long long)v);
    return mz_dup(buf);
}

MZ mz_text mz_str_bool(mz_bool b) { return b ? "yes" : "no"; }

/* Shortest text that reads back as the same float, always showing a decimal point. */
MZ mz_text mz_str_float(mz_float f) {
    char buf[400];
    double a = fabs(f);
    if (a == 0.0 || (a >= 1e-4 && a < 1e15)) {
        /* everyday sizes: plain decimals, fewest digits that read back exactly */
        for (int p = 0; p <= 25; p++) {
            snprintf(buf, sizeof buf, "%.*f", p, f);
            if (strtod(buf, NULL) == f) break;
        }
    } else {
        /* huge, tiny, inf or nan: let %g pick (it may use e-notation) */
        for (int p = 1; p <= 17; p++) {
            snprintf(buf, sizeof buf, "%.*g", p, f);
            if (strtod(buf, NULL) == f) break;
        }
    }
    if (!strpbrk(buf, ".eEnN")) strcat(buf, ".0");
    return mz_dup(buf);
}

MZ mz_int mz_int_of_float(mz_float f, int line, int col) {
    if (!(f >= -9.2233720368547758e18 && f < 9.2233720368547758e18))
        mz_fail(line, col, "this float is too big (or not a number) to turn into an int");
    return (mz_int)f;
}

/* ---------- guards: each returns the value, so it can wrap any expression ---------- */

MZ mz_int mz_guard_int(mz_int v, mz_int lo, mz_int hi, const char *ty, const char *what,
                       int line, int col) {
    if (v < lo || v > hi) {
        fprintf(stderr, "runtime error at line %d, col %d: %lld doesn't fit %s, %s\n", line, col,
                (long long)v, ty, what);
        exit(1);
    }
    return v;
}

MZ mz_float mz_guard_float(mz_float v, mz_float lo, mz_float hi, const char *ty, const char *what,
                           int line, int col) {
    if (!(v >= lo && v <= hi)) {
        fprintf(stderr, "runtime error at line %d, col %d: %s doesn't fit %s, %s\n", line, col,
                mz_str_float(v), ty, what);
        exit(1);
    }
    return v;
}

MZ mz_text mz_guard_text(mz_text s, mz_int lo, mz_int hi, const char *ty, const char *what,
                         int line, int col) {
    mz_int n = mz_text_len(s);
    if (n < lo || n > hi) {
        fprintf(stderr, "runtime error at line %d, col %d: a text of length %lld doesn't fit %s, %s\n",
                line, col, (long long)n, ty, what);
        exit(1);
    }
    return s;
}

/* ---------- integer arithmetic that refuses to silently go wrong ---------- */

MZ mz_int mz_add(mz_int a, mz_int b, int line, int col) {
    mz_int r;
    if (__builtin_add_overflow(a, b, &r)) mz_fail(line, col, "integer overflow in +");
    return r;
}

MZ mz_int mz_sub(mz_int a, mz_int b, int line, int col) {
    mz_int r;
    if (__builtin_sub_overflow(a, b, &r)) mz_fail(line, col, "integer overflow in -");
    return r;
}

MZ mz_int mz_mul(mz_int a, mz_int b, int line, int col) {
    mz_int r;
    if (__builtin_mul_overflow(a, b, &r)) mz_fail(line, col, "integer overflow in *");
    return r;
}

MZ mz_int mz_neg(mz_int a, int line, int col) {
    if (a == INT64_MIN) mz_fail(line, col, "integer overflow in negation");
    return -a;
}

MZ mz_int mz_div(mz_int a, mz_int b, int line, int col) {
    if (b == 0) mz_fail(line, col, "division by zero in div");
    if (a == INT64_MIN && b == -1) mz_fail(line, col, "integer overflow in div");
    return a / b;
}

MZ mz_int mz_mod(mz_int a, mz_int b, int line, int col) {
    if (b == 0) mz_fail(line, col, "division by zero in mod");
    if (b == -1) return 0;
    return a % b;
}

MZ mz_int mz_pow(mz_int base, mz_int exp, int line, int col) {
    if (exp < 0) mz_fail(line, col, "negative exponent on an int (use floats for that)");
    mz_int result = 1;
    while (exp > 0) {
        if (exp & 1) result = mz_mul(result, base, line, col);
        exp >>= 1;
        if (exp > 0) base = mz_mul(base, base, line, col);
    }
    return result;
}

/* ---------- float arithmetic ---------- */

MZ mz_float mz_fdiv(mz_float a, mz_float b, int line, int col) {
    if (b == 0.0) mz_fail(line, col, "division by zero");
    return a / b;
}

/* ---------- output ---------- */

MZ void mz_print(mz_text s) {
    fputs(s, stdout);
    fputc('\n', stdout);
}

/* ---------- input: asks again until the value fits its type ---------- */

MZ char *mz_read_line(const char *prompt) {
    static char buf[1024];
    fputs(prompt, stdout);
    fflush(stdout);
    if (!fgets(buf, sizeof buf, stdin)) {
        fputs("\nno more input\n", stderr);
        exit(1);
    }
    size_t n = strlen(buf);
    if (n == sizeof buf - 1 && buf[n - 1] != '\n') {
        int c; /* line too long: throw away the rest of it */
        while ((c = getchar()) != '\n' && c != EOF) {}
    }
    while (n > 0 && (buf[n - 1] == '\n' || buf[n - 1] == '\r')) buf[--n] = '\0';
    return buf;
}

MZ mz_int mz_input_int(const char *prompt, mz_int lo, mz_int hi, const char *ty) {
    for (;;) {
        char *s = mz_read_line(prompt);
        char *end;
        errno = 0;
        long long v = strtoll(s, &end, 10);
        while (*end == ' ' || *end == '\t') end++;
        if (end == s || *end != '\0' || errno == ERANGE) {
            printf("  Please type a whole number.\n");
            continue;
        }
        if (v < lo || v > hi) {
            printf("  %lld doesn't fit %s. Try again.\n", v, ty);
            continue;
        }
        return v;
    }
}

MZ mz_float mz_input_float(const char *prompt, mz_float lo, mz_float hi, const char *ty) {
    for (;;) {
        char *s = mz_read_line(prompt);
        char *end;
        double v = strtod(s, &end);
        while (*end == ' ' || *end == '\t') end++;
        if (end == s || *end != '\0' || !isfinite(v)) {
            printf("  Please type a number.\n");
            continue;
        }
        if (!(v >= lo && v <= hi)) {
            printf("  %s doesn't fit %s. Try again.\n", mz_str_float(v), ty);
            continue;
        }
        return v;
    }
}

MZ mz_text mz_input_text(const char *prompt, mz_int lo, mz_int hi, const char *ty) {
    for (;;) {
        char *s = mz_read_line(prompt);
        mz_int n = mz_text_len(s);
        if (n < lo || n > hi) {
            printf("  That text has %lld characters, which doesn't fit %s. Try again.\n",
                   (long long)n, ty);
            continue;
        }
        return mz_dup(s);
    }
}

MZ mz_bool mz_input_bool(const char *prompt) {
    for (;;) {
        char *s = mz_read_line(prompt);
        if (strcmp(s, "yes") == 0) return true;
        if (strcmp(s, "no") == 0) return false;
        printf("  Please type yes or no.\n");
    }
}

#endif
