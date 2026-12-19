#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <Vision/Vision.h>
#import <dispatch/dispatch.h>
#import <stdbool.h>
#import <stdlib.h>
#import <string.h>

static char *copy_utf8_cstr(NSString *str) {
    if (!str) {
        return NULL;
    }
    const char *utf8 = [str UTF8String];
    if (!utf8) {
        return NULL;
    }
    return strdup(utf8);
}

static VNRecognizeTextRequest *create_ocr_request(float min_text_height) {
    VNRecognizeTextRequest *req = [[VNRecognizeTextRequest alloc] init];
    req.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
    req.usesLanguageCorrection = NO;
    req.minimumTextHeight = (min_text_height > 0.0f) ? min_text_height : 0.012f;
    req.recognitionLanguages = @[ @"zh-Hans", @"zh-Hant", @"en-US" ];
    return req;
}

void skyglide_vision_ocr_warmup(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        @autoreleasepool {
            CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
            if (!cs) {
                return;
            }
            CGContextRef ctx = CGBitmapContextCreate(
                NULL,
                64,
                32,
                8,
                64 * 4,
                cs,
                (CGBitmapInfo)kCGImageAlphaPremultipliedLast
            );
            if (ctx) {
                CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
                CGContextFillRect(ctx, CGRectMake(0.0, 0.0, 64.0, 32.0));
                CGImageRef img = CGBitmapContextCreateImage(ctx);
                if (img) {
                    VNRecognizeTextRequest *req = create_ocr_request(0.012f);
                    VNImageRequestHandler *handler =
                        [[VNImageRequestHandler alloc] initWithCGImage:img options:@{}];
                    NSError *err = nil;
                    [handler performRequests:@[ req ] error:&err];
                    CGImageRelease(img);
                }
                CGContextRelease(ctx);
            }
            CGColorSpaceRelease(cs);
        }
    });
}

char *skyglide_vision_ocr_recognize_json(
    const uint8_t *image_bytes,
    size_t len,
    float min_text_height,
    char **out_error
) {
    if (out_error) {
        *out_error = NULL;
    }
    if (!image_bytes || len == 0) {
        if (out_error) {
            *out_error = strdup("empty image buffer");
        }
        return NULL;
    }

    @autoreleasepool {
        NSData *data = [NSData dataWithBytesNoCopy:(void *)image_bytes
                                            length:len
                                      freeWhenDone:NO];
        VNRecognizeTextRequest *req = create_ocr_request(min_text_height);
        VNImageRequestHandler *handler =
            [[VNImageRequestHandler alloc] initWithData:data options:@{}];

        NSError *err = nil;
        BOOL ok = [handler performRequests:@[ req ] error:&err];
        if (!ok) {
            if (out_error) {
                NSString *msg = err ? err.localizedDescription : @"Vision OCR request failed";
                *out_error = copy_utf8_cstr(msg);
            }
            return NULL;
        }

        NSMutableArray *items = [NSMutableArray arrayWithCapacity:req.results.count];
        for (VNRecognizedTextObservation *obs in req.results) {
            VNRecognizedText *top = [[obs topCandidates:1] firstObject];
            if (!top || top.string.length == 0) {
                continue;
            }
            NSString *text = top.string;
            CGRect bb = obs.boundingBox;

            NSMutableArray *charBoxes = [NSMutableArray arrayWithCapacity:text.length];
            NSUInteger utf16Idx = 0;
            NSUInteger utf8Offset = 0;
            while (utf16Idx < text.length) {
                NSRange cr = [text rangeOfComposedCharacterSequenceAtIndex:utf16Idx];
                NSString *sub = [text substringWithRange:cr];
                NSUInteger subUtf8Len = [sub lengthOfBytesUsingEncoding:NSUTF8StringEncoding];

                NSError *boxErr = nil;
                VNRectangleObservation *rectObs = [top boundingBoxForRange:cr error:&boxErr];
                CGRect cb = rectObs ? rectObs.boundingBox : bb;
                [charBoxes addObject:@{
                    @"byteStart" : @(utf8Offset),
                    @"byteEnd" : @(utf8Offset + subUtf8Len),
                    @"bbox" : @{
                        @"x" : @(cb.origin.x),
                        @"y" : @(cb.origin.y),
                        @"width" : @(cb.size.width),
                        @"height" : @(cb.size.height),
                    },
                }];

                utf8Offset += subUtf8Len;
                utf16Idx = NSMaxRange(cr);
            }

            [items addObject:@{
                @"text" : text,
                @"confidence" : @(top.confidence),
                @"bbox" : @{
                    @"x" : @(bb.origin.x),
                    @"y" : @(bb.origin.y),
                    @"width" : @(bb.size.width),
                    @"height" : @(bb.size.height),
                },
                @"chars" : charBoxes,
            }];
        }

        NSError *jsonErr = nil;
        NSData *jsonData = [NSJSONSerialization dataWithJSONObject:items options:0 error:&jsonErr];
        if (!jsonData) {
            if (out_error) {
                NSString *msg =
                    jsonErr ? jsonErr.localizedDescription : @"failed to serialize OCR JSON";
                *out_error = copy_utf8_cstr(msg);
            }
            return NULL;
        }

        NSString *jsonStr = [[NSString alloc] initWithData:jsonData encoding:NSUTF8StringEncoding];
        return copy_utf8_cstr(jsonStr);
    }
}

void skyglide_vision_ocr_free_str(char *ptr) {
    if (ptr) {
        free(ptr);
    }
}

uint8_t *skyglide_encode_rgba_jpeg(
    const uint8_t *rgba,
    uint32_t width,
    uint32_t height,
    float quality,
    size_t *out_len,
    char **out_error
) {
    if (out_len) {
        *out_len = 0;
    }
    if (out_error) {
        *out_error = NULL;
    }
    if (!rgba || width == 0 || height == 0 || !out_len) {
        if (out_error) {
            *out_error = strdup("invalid RGBA buffer or dimensions for JPEG encoding");
        }
        return NULL;
    }

    @autoreleasepool {
        size_t bytes_per_row = (size_t)width * 4;
        size_t total_bytes = bytes_per_row * (size_t)height;

        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        if (!cs) {
            cs = CGColorSpaceCreateDeviceRGB();
        }
        if (!cs) {
            if (out_error) {
                *out_error = strdup("failed to create RGB colorspace");
            }
            return NULL;
        }

        CGDataProviderRef provider = CGDataProviderCreateWithData(NULL, rgba, total_bytes, NULL);
        if (!provider) {
            CGColorSpaceRelease(cs);
            if (out_error) {
                *out_error = strdup("failed to create CGDataProvider");
            }
            return NULL;
        }

        CGImageRef cgImage = CGImageCreate(
            (size_t)width,
            (size_t)height,
            8,
            32,
            bytes_per_row,
            cs,
            (CGBitmapInfo)(kCGBitmapByteOrderDefault | kCGImageAlphaNoneSkipLast),
            provider,
            NULL,
            false,
            kCGRenderingIntentDefault
        );
        CGDataProviderRelease(provider);
        CGColorSpaceRelease(cs);

        if (!cgImage) {
            if (out_error) {
                *out_error = strdup("failed to create CGImage from RGBA buffer");
            }
            return NULL;
        }

        NSMutableData *outData = [NSMutableData data];
        CGImageDestinationRef dest = CGImageDestinationCreateWithData(
            (__bridge CFMutableDataRef)outData,
            CFSTR("public.jpeg"),
            1,
            NULL
        );
        if (!dest) {
            CGImageRelease(cgImage);
            if (out_error) {
                *out_error = strdup("failed to create ImageIO JPEG destination");
            }
            return NULL;
        }

        float q = quality;
        if (q < 0.1f) {
            q = 0.1f;
        } else if (q > 1.0f) {
            q = 1.0f;
        }
        NSDictionary *props = @{
            (__bridge NSString *)kCGImageDestinationLossyCompressionQuality : @(q),
        };
        CGImageDestinationAddImage(dest, cgImage, (__bridge CFDictionaryRef)props);
        BOOL finalized = CGImageDestinationFinalize(dest);
        CFRelease(dest);
        CGImageRelease(cgImage);

        if (!finalized || outData.length == 0) {
            if (out_error) {
                *out_error = strdup("ImageIO failed to finalize JPEG image");
            }
            return NULL;
        }

        uint8_t *buf = (uint8_t *)malloc(outData.length);
        if (!buf) {
            if (out_error) {
                *out_error = strdup("out of memory allocating JPEG output buffer");
            }
            return NULL;
        }
        memcpy(buf, outData.bytes, outData.length);
        *out_len = outData.length;
        return buf;
    }
}

void skyglide_free_bytes(uint8_t *ptr) {
    if (ptr) {
        free(ptr);
    }
}

bool skyglide_activate_app_pid(int32_t pid) {
    if (pid <= 0) {
        return false;
    }
    @autoreleasepool {
        NSRunningApplication *app =
            [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
        if (!app) {
            return false;
        }
        return [app activateWithOptions:NSApplicationActivateAllWindows];
    }
}

char *skyglide_list_running_apps_json(void) {
    @autoreleasepool {
        NSArray<NSRunningApplication *> *apps =
            [[NSWorkspace sharedWorkspace] runningApplications];
        NSMutableArray *items = [NSMutableArray arrayWithCapacity:apps.count];
        for (NSRunningApplication *app in apps) {
            pid_t pid = app.processIdentifier;
            if (pid <= 0) {
                continue;
            }
            NSString *name = app.localizedName ?: @"";
            NSString *bid = app.bundleIdentifier ?: @"";
            [items addObject:@{
                @"pid" : @(pid),
                @"name" : name,
                @"bundleId" : bid,
            }];
        }
        NSError *err = nil;
        NSData *jsonData = [NSJSONSerialization dataWithJSONObject:items options:0 error:&err];
        if (!jsonData) {
            return strdup("[]");
        }
        NSString *jsonStr = [[NSString alloc] initWithData:jsonData encoding:NSUTF8StringEncoding];
        return copy_utf8_cstr(jsonStr);
    }
}
