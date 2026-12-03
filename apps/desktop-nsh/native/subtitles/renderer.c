#include <ass/ass.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    ASS_Library *library;
    ASS_Renderer *renderer;
    ASS_Track *track;
    int width, height;
} CaptionRenderer;

#define API __declspec(dllexport)

API void caption_close(CaptionRenderer *c) {
    if (!c) return;
    if (c->track) ass_free_track(c->track);
    if (c->renderer) ass_renderer_done(c->renderer);
    if (c->library) ass_library_done(c->library);
    free(c);
}

API CaptionRenderer *caption_open(char *data, size_t length) {
    CaptionRenderer *c = calloc(1, sizeof *c);
    if (!c) return NULL;
    c->library = ass_library_init();
    if (!c->library) goto fail;
    ass_set_extract_fonts(c->library, 1);
    c->renderer = ass_renderer_init(c->library);
    if (!c->renderer) goto fail;
    ass_set_fonts(c->renderer, NULL, "Microsoft YaHei", ASS_FONTPROVIDER_AUTODETECT, NULL, 1);
    c->track = ass_read_memory(c->library, data, length, "UTF-8");
    if (!c->track || !c->track->n_events) goto fail;
    return c;
fail:
    caption_close(c);
    return NULL;
}

// Return 0 for the same bitmap, 1 for a changed frame, 2 for a clear frame.
// libass owns all ASS_Image nodes until the next call for this renderer.
API int caption_render(CaptionRenderer *c, int64_t time_ms, int w, int h, uint8_t *rgba, size_t length) {
    if (!c || w < 1 || h < 1 || w > 1920 || h > 1920 || length != (size_t)w*h*4) return -1;
    int resized = w != c->width || h != c->height;
    if (resized) {
        ass_set_frame_size(c->renderer, w, h);
        ass_set_storage_size(c->renderer, w, h);
        c->width = w;
        c->height = h;
    }
    int changed = 0;
    ASS_Image *images = ass_render_frame(c->renderer, c->track, time_ms, &changed);
    if (!resized && !changed) return 0;
    if (!images) return 2;
    memset(rgba, 0, length);
    for (const ASS_Image *img = images; img; img = img->next) {
        const uint32_t color = img->color;
        const unsigned opacity = 255 - (color & 255);
        if (!opacity || !img->bitmap || img->w <= 0 || img->h <= 0) continue;
        for (int y = 0; y < img->h; ++y) {
            const int yy = img->dst_y + y;
            if (yy < 0 || yy >= h) continue;
            for (int x = 0; x < img->w; ++x) {
                const int xx = img->dst_x + x;
                if (xx < 0 || xx >= w) continue;
                const unsigned a = (img->bitmap[(size_t)y*img->stride+x]*opacity+127)/255;
                if (!a) continue;
                uint8_t *p = rgba+((size_t)yy*w+xx)*4;
                const unsigned remaining = (p[3]*(255-a)+127)/255;
                const unsigned total = a+remaining;
                for (int k = 0; k < 3; ++k) {
                    unsigned src = (color >> (24-8*k)) & 255;
                    p[k] = (uint8_t)((src*a+p[k]*remaining+total/2)/total);
                }
                p[3] = (uint8_t)total;
            }
        }
    }
    return 1;
}
