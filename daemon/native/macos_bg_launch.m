#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#import <stdbool.h>
#import <stdint.h>
#import <stdlib.h>
#import <string.h>
#import <unistd.h>

static char *bg_copy_utf8_cstr(NSString *str) {
    if (!str) {
        return NULL;
    }
    const char *utf8 = [str UTF8String];
    if (!utf8) {
        return NULL;
    }
    return strdup(utf8);
}

int32_t skyglide_frontmost_pid(void) {
    @autoreleasepool {
        NSRunningApplication *front = [[NSWorkspace sharedWorkspace] frontmostApplication];
        if (!front) {
            return 0;
        }
        return (int32_t)front.processIdentifier;
    }
}

bool skyglide_restore_frontmost_pid(int32_t pid) {
    if (pid <= 0) {
        return false;
    }
    @autoreleasepool {
        NSRunningApplication *front = [[NSWorkspace sharedWorkspace] frontmostApplication];
        if (front && (int32_t)front.processIdentifier == pid) {
            return true;
        }
        NSRunningApplication *target =
            [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)pid];
        if (!target || target.isTerminated) {
            return false;
        }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        BOOL ok = [target activateWithOptions:NSApplicationActivateIgnoringOtherApps];
#pragma clang diagnostic pop
        if (!ok) {
            ok = [target activateWithOptions:NSApplicationActivateAllWindows];
        }
        return ok ? true : false;
    }
}

static NSURL *resolve_app_bundle_url(NSString *query) {
    if (!query || query.length == 0) {
        return nil;
    }
    NSString *trimmed =
        [query stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceAndNewlineCharacterSet]];
    if (trimmed.length == 0) {
        return nil;
    }

    NSFileManager *fm = [NSFileManager defaultManager];

    // 1. Direct path (supports ~/ prefix)
    NSString *expanded = [trimmed stringByExpandingTildeInPath];
    if ([expanded hasPrefix:@"/"] && [fm fileExistsAtPath:expanded]) {
        return [NSURL fileURLWithPath:expanded];
    }

    // 2. Bundle identifier lookup
    NSURL *byBundleId = [[NSWorkspace sharedWorkspace] URLForApplicationWithBundleIdentifier:trimmed];
    if (byBundleId) {
        return byBundleId;
    }

    // 3. Running applications exact / case-insensitive match by name or bundle ID
    NSString *lower = [trimmed lowercaseString];
    for (NSRunningApplication *app in [[NSWorkspace sharedWorkspace] runningApplications]) {
        if (!app.bundleURL) {
            continue;
        }
        NSString *locName = app.localizedName ?: @"";
        NSString *bid = app.bundleIdentifier ?: @"";
        if ([[locName lowercaseString] isEqualToString:lower] ||
            [[bid lowercaseString] isEqualToString:lower]) {
            return app.bundleURL;
        }
    }

    // 4. Standard macOS application directories
    NSString *appSuffix =
        [[trimmed lowercaseString] hasSuffix:@".app"] ? trimmed : [trimmed stringByAppendingString:@".app"];
    NSString *appSuffixLower = [appSuffix lowercaseString];

    NSMutableArray<NSString *> *searchDirs = [NSMutableArray arrayWithArray:@[
        @"/Applications",
        @"/System/Applications",
        @"/System/Applications/Utilities",
        @"/Applications/Utilities",
    ]];
    NSString *homeApps = [NSHomeDirectory() stringByAppendingPathComponent:@"Applications"];
    if (homeApps.length > 0) {
        [searchDirs addObject:homeApps];
    }

    for (NSString *dir in searchDirs) {
        NSString *direct = [dir stringByAppendingPathComponent:appSuffix];
        if ([fm fileExistsAtPath:direct]) {
            return [NSURL fileURLWithPath:direct];
        }
        NSArray<NSString *> *entries = [fm contentsOfDirectoryAtPath:dir error:nil];
        for (NSString *entry in entries) {
            if ([[entry lowercaseString] isEqualToString:appSuffixLower]) {
                return [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:entry]];
            }
        }
    }

    // 5. LaunchServices fallback by app name (strip trailing .app if needed)
    NSString *bareName = [[trimmed lowercaseString] hasSuffix:@".app"]
        ? [trimmed substringToIndex:(trimmed.length - 4)]
        : trimmed;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    NSString *fullPath = [[NSWorkspace sharedWorkspace] fullPathForApplication:bareName];
#pragma clang diagnostic pop
    if (fullPath.length > 0 && [fm fileExistsAtPath:fullPath]) {
        return [NSURL fileURLWithPath:fullPath];
    }

    return nil;
}

static NSArray<NSString *> *parse_args_json(const char *args_json) {
    if (!args_json || args_json[0] == '\0') {
        return nil;
    }
    NSData *data = [NSData dataWithBytes:args_json length:strlen(args_json)];
    NSError *err = nil;
    id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:&err];
    if (err || ![obj isKindOfClass:[NSArray class]]) {
        return nil;
    }
    NSMutableArray<NSString *> *out = [NSMutableArray array];
    for (id item in (NSArray *)obj) {
        if ([item isKindOfClass:[NSString class]]) {
            [out addObject:(NSString *)item];
        }
    }
    return out;
}

static pid_t find_running_pid_for_bundle_url(NSURL *appURL) {
    if (!appURL) {
        return 0;
    }
    NSString *targetPath = [appURL.path stringByStandardizingPath];
    for (NSRunningApplication *app in [[NSWorkspace sharedWorkspace] runningApplications]) {
        if (!app.bundleURL || app.isTerminated) {
            continue;
        }
        NSString *curPath = [app.bundleURL.path stringByStandardizingPath];
        if ([curPath isEqualToString:targetPath]) {
            return app.processIdentifier;
        }
    }
    return 0;
}

bool skyglide_launch_background(
    const char *app_or_bundle_or_path,
    const char *url_nullable,
    const char *args_json_nullable,
    bool new_instance,
    int32_t *out_pid,
    bool *out_focus_preserved,
    char **out_error
) {
    if (out_pid) {
        *out_pid = 0;
    }
    if (out_focus_preserved) {
        *out_focus_preserved = true;
    }
    if (out_error) {
        *out_error = NULL;
    }
    if (!app_or_bundle_or_path || app_or_bundle_or_path[0] == '\0') {
        if (out_error) {
            *out_error = strdup("app_or_bundle_or_path must be non-empty");
        }
        return false;
    }

    @autoreleasepool {
        // 1. Record current frontmost application BEFORE touching NSWorkspace.
        pid_t saved_frontmost =
            [[NSWorkspace sharedWorkspace] frontmostApplication].processIdentifier;

        NSString *query = [NSString stringWithUTF8String:app_or_bundle_or_path];
        NSURL *appURL = resolve_app_bundle_url(query);
        if (!appURL) {
            if (out_error) {
                NSString *msg =
                    [NSString stringWithFormat:@"application bundle not found for `%@`", query];
                *out_error = bg_copy_utf8_cstr(msg);
            }
            return false;
        }

        NSWorkspaceOpenConfiguration *config = [NSWorkspaceOpenConfiguration configuration];
        config.activates = NO;
        config.hides = NO;
        config.createsNewApplicationInstance = new_instance ? YES : NO;

        NSArray<NSString *> *parsedArgs = parse_args_json(args_json_nullable);
        if (parsedArgs && parsedArgs.count > 0) {
            config.arguments = parsedArgs;
        }

        NSURL *targetUrl = nil;
        if (url_nullable && url_nullable[0] != '\0') {
            NSString *urlStr = [NSString stringWithUTF8String:url_nullable];
            if (urlStr.length > 0) {
                targetUrl = [NSURL URLWithString:urlStr];
            }
        }

        __block pid_t launchedPid = 0;
        __block NSString *launchErrMsg = nil;
        dispatch_semaphore_t sem = dispatch_semaphore_create(0);

        void (^completion)(NSRunningApplication *, NSError *) =
            ^(NSRunningApplication *app, NSError *error) {
                if (app) {
                    launchedPid = app.processIdentifier;
                }
                if (error) {
                    launchErrMsg = error.localizedDescription ?: @"NSWorkspace background open failed";
                }
                dispatch_semaphore_signal(sem);
            };

        if (targetUrl && (!parsedArgs || parsedArgs.count == 0)) {
            [[NSWorkspace sharedWorkspace] openURLs:@[ targetUrl ]
                               withApplicationAtURL:appURL
                                      configuration:config
                                  completionHandler:completion];
        } else {
            [[NSWorkspace sharedWorkspace] openApplicationAtURL:appURL
                                                  configuration:config
                                              completionHandler:completion];
        }

        dispatch_time_t timeout = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(4 * NSEC_PER_SEC));
        long waitRes = dispatch_semaphore_wait(sem, timeout);
        if (waitRes != 0) {
            if (out_error) {
                *out_error = strdup("timed out waiting for NSWorkspace background launch");
            }
            if (saved_frontmost > 0) {
                skyglide_restore_frontmost_pid((int32_t)saved_frontmost);
            }
            return false;
        }

        if (launchErrMsg != nil) {
            if (out_error) {
                *out_error = bg_copy_utf8_cstr(launchErrMsg);
            }
            if (saved_frontmost > 0) {
                skyglide_restore_frontmost_pid((int32_t)saved_frontmost);
            }
            return false;
        }

        // FocusRestoreGuard: guard across 40ms, 120ms, 240ms, 350ms checkpoints so even apps
        // that call NSApp.activate during startup/URL-open cannot steal the user's screen.
        const useconds_t delays_us[4] = { 40000, 80000, 120000, 110000 };
        for (int i = 0; i < 4; i++) {
            usleep(delays_us[i]);
            if (saved_frontmost > 0) {
                pid_t cur =
                    [[NSWorkspace sharedWorkspace] frontmostApplication].processIdentifier;
                if (cur != saved_frontmost) {
                    skyglide_restore_frontmost_pid((int32_t)saved_frontmost);
                }
            }
        }

        BOOL preserved = YES;
        if (saved_frontmost > 0) {
            pid_t finalFront =
                [[NSWorkspace sharedWorkspace] frontmostApplication].processIdentifier;
            if (finalFront != saved_frontmost) {
                skyglide_restore_frontmost_pid((int32_t)saved_frontmost);
                usleep(30000);
                finalFront =
                    [[NSWorkspace sharedWorkspace] frontmostApplication].processIdentifier;
            }
            preserved = (finalFront == saved_frontmost);
        }

        if (launchedPid <= 0) {
            launchedPid = find_running_pid_for_bundle_url(appURL);
        } else if (new_instance) {
            // For Chromium singletons, the newly spawned helper process forwards `--new-window`
            // and exits; resolve the surviving primary browser PID if the helper terminated.
            NSRunningApplication *spawned =
                [NSRunningApplication runningApplicationWithProcessIdentifier:launchedPid];
            if (!spawned || spawned.isTerminated) {
                pid_t primaryPid = find_running_pid_for_bundle_url(appURL);
                if (primaryPid > 0) {
                    launchedPid = primaryPid;
                }
            }
        }

        if (out_pid) {
            *out_pid = (int32_t)launchedPid;
        }
        if (out_focus_preserved) {
            *out_focus_preserved = preserved ? true : false;
        }
        return true;
    }
}

void skyglide_bg_free_str(char *ptr) {
    if (ptr) {
        free(ptr);
    }
}
