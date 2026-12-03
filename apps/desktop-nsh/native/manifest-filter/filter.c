// No QuickJS standard library, module loader, host objects or I/O callbacks
// are installed. The child reads one expression, returns one string, exits.
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <io.h>
#include <fcntl.h>
#include <quickjs.h>

#define MAX_BYTES (4u * 1024u * 1024u)
static DWORD WINAPI watchdog(void *unused) {
    (void)unused;
    Sleep(3000);
    TerminateProcess(GetCurrentProcess(), 4);
    return 0;
}
static int expired(JSRuntime *rt, void *deadline) {
    (void)rt;
    return GetTickCount64() >= *(ULONGLONG*)deadline;
}
int main(void) {
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);
    HANDLE timer = CreateThread(NULL, 0, watchdog, NULL, 0, NULL);
    if (!timer) return 3;
    CloseHandle(timer);
    char *source = malloc(MAX_BYTES + 1);
    if (!source) return 2;
    size_t count = fread(source, 1, MAX_BYTES + 1, stdin);
    if (count > MAX_BYTES || ferror(stdin)) return 2;
    source[count] = 0;
    JSRuntime *rt = JS_NewRuntime();
    if (!rt) return 3;
    JS_SetMemoryLimit(rt, 24u * 1024u * 1024u);
    JS_SetMaxStackSize(rt, 512u * 1024u);
    ULONGLONG deadline = GetTickCount64() + 180;
    JS_SetInterruptHandler(rt, expired, &deadline);
    JSContext *ctx = JS_NewContext(rt);
    if (!ctx) return 3;
    JSValue result = JS_Eval(ctx, source, count, "manifest", JS_EVAL_TYPE_GLOBAL);
    free(source);
    int status = 1;
    if (JS_IsString(result)) {
        size_t length = 0;
        const char *value = JS_ToCStringLen(ctx, &length, result);
        if (value && length && length <= MAX_BYTES &&
            fwrite(value, 1, length, stdout) == length) status = 0;
        if (value) JS_FreeCString(ctx, value);
    }
    JS_FreeValue(ctx, result);
    JS_FreeContext(ctx);
    JS_FreeRuntime(rt);
    return status;
}
