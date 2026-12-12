/* A structured-exception guard for the patch's hooks. The game's IL2CPP code can fault on a field
 * the patch dereferences; upstream wraps each risky body in __try/__except and falls back to the
 * original on a fault. Rust has no native SEH, so this one function runs a Rust callback under
 * __try and reports whether it completed without an exception. */
typedef int (*seh_body)(void *ctx);

int rektroom_seh_try(seh_body body, void *ctx) {
    __try {
        body(ctx);
        return 1;
    } __except (1 /* EXCEPTION_EXECUTE_HANDLER */) {
        return 0;
    }
}
