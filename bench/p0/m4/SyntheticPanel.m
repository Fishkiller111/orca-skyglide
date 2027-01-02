// Passive target for one SkyGlide background AXPress. No automation APIs,
// input fields, network or access to any other application. Write only this
// fixture's counters next to its own temporary bundle.
#import <Cocoa/Cocoa.h>

@interface Fixture : NSPanel
@property(nonatomic) NSUInteger presses;
@property(nonatomic) NSUInteger activations;
@property(nonatomic) NSUInteger keyEvents;
@property(nonatomic, strong) NSButton *probe;
@end
@implementation Fixture
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)save:(BOOL)finished {
    NSDictionary *result = @{
        @"finished": @(finished), @"presses": @(self.presses),
        @"activated": @(self.activations), @"keyEvents": @(self.keyEvents),
        @"changed": @([self.probe.title isEqualToString:@"M4Tapped42"] && !self.probe.enabled),
        @"windowId": @(self.windowNumber), @"pid": @(NSProcessInfo.processInfo.processIdentifier)
    };
    NSURL *file = [[NSBundle.mainBundle.bundleURL URLByDeletingLastPathComponent]
                   URLByAppendingPathComponent:@"SGM4Proof.result"];
    [[NSJSONSerialization dataWithJSONObject:result options:0 error:NULL]
        writeToURL:file atomically:YES];
}
- (void)activated:(NSNotification *)note { self.activations++; [self save:NO]; }
- (void)becameKey:(NSNotification *)note { self.keyEvents++; [self save:NO]; }
- (void)advance:(NSButton *)sender {
    self.presses++;
    sender.title = @"M4Tapped42";
    sender.enabled = NO;
    [self save:NO];
}
@end

int main(void) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        Fixture *panel = [[Fixture alloc] initWithContentRect:NSMakeRect(80, 80, 320, 112)
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskNonactivatingPanel
            backing:NSBackingStoreBuffered defer:NO];
        panel.title = @"M4Synthetic42";
        panel.hidesOnDeactivate = NO;
        panel.restorable = NO;
        panel.level = NSNormalWindowLevel;
        panel.ignoresMouseEvents = YES;
        NSButton *button = [NSButton buttonWithTitle:@"M4Check42" target:panel action:@selector(advance:)];
        panel.probe = button;
        NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
        [nc addObserver:panel selector:@selector(activated:) name:NSApplicationDidBecomeActiveNotification object:app];
        [nc addObserver:panel selector:@selector(becameKey:) name:NSWindowDidBecomeKeyNotification object:panel];
        [nc addObserver:panel selector:@selector(becameKey:) name:NSWindowDidBecomeMainNotification object:panel];
        button.frame = NSMakeRect(60, 34, 200, 40);
        [panel.contentView addSubview:button];
        [panel orderBack:nil];
        [panel save:NO];
        [NSTimer scheduledTimerWithTimeInterval:30 repeats:NO block:^(NSTimer *t) {
            [panel save:YES];
            [panel orderOut:nil];
            [app terminate:nil];
        }];
        [app run];
    }
}
