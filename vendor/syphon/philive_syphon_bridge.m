#import <Cocoa/Cocoa.h>
#import <OpenGL/OpenGL.h>
#import "SyphonOpenGLServer.h"
#include <stdint.h>

typedef struct PhiLiveSyphonHandle {
    SyphonOpenGLServer *server;
    uint32_t width;
    uint32_t height;
} PhiLiveSyphonHandle;

void *philive_syphon_create(const char *name_utf8, uint32_t width, uint32_t height) {
    @autoreleasepool {
        CGLContextObj ctx = CGLGetCurrentContext();
        if (ctx == NULL) {
            NSOpenGLContext *nsCtx = [NSOpenGLContext currentContext];
            if (nsCtx != nil) {
                ctx = [nsCtx CGLContextObj];
            }
        }
        if (ctx == NULL) {
            return NULL;
        }
        NSString *name = name_utf8 ? [NSString stringWithUTF8String:name_utf8] : @"PhiLive";
        SyphonOpenGLServer *srv = [[SyphonOpenGLServer alloc] initWithName:name context:ctx options:nil];
        if (srv == nil) {
            return NULL;
        }
        PhiLiveSyphonHandle *h = (PhiLiveSyphonHandle *)calloc(1, sizeof(PhiLiveSyphonHandle));
        if (!h) {
            [srv stop];
            return NULL;
        }
        h->server = srv;
        h->width = width;
        h->height = height;
        return (void *)h;
    }
}

void philive_syphon_publish_tex2d(void *handle, uint32_t tex_id, uint32_t width, uint32_t height, int flipped) {
    if (!handle || tex_id == 0) {
        return;
    }
    @autoreleasepool {
        PhiLiveSyphonHandle *h = (PhiLiveSyphonHandle *)handle;
        if (h->server == nil) {
            return;
        }
        NSSize sz = NSMakeSize((CGFloat)width, (CGFloat)height);
        NSRect reg = NSMakeRect(0.0, 0.0, (CGFloat)width, (CGFloat)height);
        [h->server publishFrameTexture:(GLuint)tex_id
                         textureTarget:0x0DE1 /* GL_TEXTURE_2D */
                           imageRegion:reg
                     textureDimensions:sz
                               flipped:(flipped ? YES : NO)];
    }
}

int philive_syphon_has_clients(void *handle) {
    if (!handle) {
        return 0;
    }
    @autoreleasepool {
        PhiLiveSyphonHandle *h = (PhiLiveSyphonHandle *)handle;
        if (h->server == nil) {
            return 0;
        }
        return [h->server hasClients] ? 1 : 0;
    }
}

void philive_syphon_destroy(void *handle) {
    if (!handle) {
        return;
    }
    @autoreleasepool {
        PhiLiveSyphonHandle *h = (PhiLiveSyphonHandle *)handle;
        if (h->server != nil) {
            [h->server stop];
            h->server = nil;
        }
        free(h);
    }
}
