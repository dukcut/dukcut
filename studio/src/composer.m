#import <Cocoa/Cocoa.h>

// AppKit owns selection, undo, marked text (IME) and scroll position.
// GPUI owns layout and drains submit/cancel on its main-thread render pass.
@interface DukComposer : NSScrollView
@property(nonatomic, strong) NSTextView *editor;
@property(nonatomic, strong) id monitor;
@property(nonatomic, strong) NSUndoManager *history;
@property(nonatomic) int command;
@end

@interface DukText : NSTextView
@property(nonatomic, copy) NSString *placeholder;
@end
@implementation DukText
- (void)drawRect:(NSRect)rect {
    [super drawRect:rect];
    if (!self.string.length) {
        [self.placeholder drawAtPoint:NSMakePoint(6,5) withAttributes:@{
            NSFontAttributeName:self.font, NSForegroundColorAttributeName:[self.textColor colorWithAlphaComponent:0.62]
        }];
    }
}
- (NSUndoManager *)undoManager {
    return ((DukComposer *)self.enclosingScrollView).history;
}
- (void)didChangeText {
    [super didChangeText];
    if (!self.hasMarkedText) [self scrollRangeToVisible:self.selectedRange];
}
- (void)keyDown:(NSEvent *)event {
    if (!self.hasMarkedText) {
        DukComposer *view = (DukComposer *)self.enclosingScrollView;
        if (event.keyCode == 53) {
            view.command = 2;
            return;
        }
        if (event.keyCode == 36 || event.keyCode == 76) {
            if (event.modifierFlags & (NSEventModifierFlagShift | NSEventModifierFlagOption))
                [self insertNewline:nil];
            else view.command = 1;
            return;
        }
    }
    [super keyDown:event];
}
@end

@implementation DukComposer
- (void)dealloc {
    if (_monitor) [NSEvent removeMonitor:_monitor];
}
- (instancetype)initWithPlaceholder:(NSString *)placeholder {
    self = [super initWithFrame:NSMakeRect(0,0,300,90)];
    if (!self) return nil;
    self.history = [NSUndoManager new];
    // Keep text and caret invalidations off the host CAMetalLayer.
    self.wantsLayer = YES;
    self.hidden = YES;
    self.automaticallyAdjustsContentInsets = NO;
    self.contentInsets = NSEdgeInsetsZero;
    self.hasVerticalScroller = YES;
    self.autohidesScrollers = YES;
    self.drawsBackground = NO;
    DukText *text = [[DukText alloc] initWithFrame:self.contentView.bounds];
    self.editor = text;
    text.placeholder = placeholder;
    text.richText = NO;
    text.importsGraphics = NO;
    text.allowsUndo = YES;
    text.automaticQuoteSubstitutionEnabled = NO;
    text.automaticDashSubstitutionEnabled = NO;
    text.automaticTextReplacementEnabled = NO;
    text.font = [NSFont systemFontOfSize:14];
    text.drawsBackground = NO;
    text.textContainerInset = NSMakeSize(2,5);
    text.minSize = NSMakeSize(0,0);
    text.maxSize = NSMakeSize(CGFLOAT_MAX,CGFLOAT_MAX);
    text.verticallyResizable = YES;
    text.horizontallyResizable = NO;
    text.autoresizingMask = NSViewWidthSizable;
    text.textContainer.containerSize = NSMakeSize(self.contentSize.width,CGFLOAT_MAX);
    text.textContainer.widthTracksTextView = YES;
    self.documentView = text;
    // GPUI handles key equivalents on the host NSView before its children.
    __weak DukComposer *weak = self;
    self.monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown|NSEventMaskLeftMouseDown|NSEventMaskScrollWheel handler:^NSEvent *(NSEvent *event){
        DukComposer *view = weak;
        if (!view || view.hidden || event.window != view.window) return event;
        // Route the wheel by pointer position, even before the field has focus.
        if (event.type == NSEventTypeScrollWheel) {
            if (!NSPointInRect([view convertPoint:event.locationInWindow fromView:nil],view.bounds)) return event;
            [view scrollWheel:event];
            return nil;
        }
        if (view.window.firstResponder != view.editor) return event;
        if (event.type == NSEventTypeLeftMouseDown) {
            if (!NSPointInRect([view convertPoint:event.locationInWindow fromView:nil],view.bounds))
                [view.window makeFirstResponder:view.superview];
            return event;
        }
        if (!(event.modifierFlags & NSEventModifierFlagCommand)) return event;
        NSString *key = event.charactersIgnoringModifiers.lowercaseString;
        if ([key isEqual:@"a"]) [view.editor selectAll:nil];
        else if ([key isEqual:@"x"]) [view.editor cut:nil];
        else if ([key isEqual:@"c"]) [view.editor copy:nil];
        else if ([key isEqual:@"v"]) [view.editor paste:nil];
        else if ([key isEqual:@"z"]) {
            if (event.modifierFlags & NSEventModifierFlagShift) [view.history redo];
            else [view.history undo];
        } else return event;
        return nil;
    }];
    return self;
}
@end

void *duk_new(NSView *host, unsigned kind) {
    DukComposer *view = [[DukComposer alloc] initWithPlaceholder:kind == 2 ? @"" : kind == 1 ? @"Write a note…" : @"Describe an edit…"];
    [host addSubview:view];
    return (__bridge_retained void *)view;
}
void duk_drop(void *ptr) {
    DukComposer *view = (__bridge_transfer DukComposer *)ptr;
    [view.history removeAllActions];
    [view removeFromSuperview];
}
void duk_blur(DukComposer *view, bool hide) {
    if (view.window.firstResponder == view.editor) [view.window makeFirstResponder:view.superview];
    if (hide && !view.hidden) view.hidden = YES;
}
bool duk_focused(DukComposer *view) { return view.window.firstResponder == view.editor; }
int duk_command(DukComposer *view) {
    int command = view.command;
    view.command = 0;
    return command;
}
#if STUDIO_TEST
static int layoutCount;
#endif
void duk_layout(DukComposer *view,double x,double y,double w,double h,bool focus,unsigned rgb) {
#if STUDIO_TEST
    layoutCount++;
#endif
    NSView *host = view.superview;
    NSRect frame = NSMakeRect(x,host.isFlipped ? y : host.bounds.size.height-y-h,w,h);
    if (!NSEqualRects(frame,view.frame)) {
        view.frame = frame;
        [view layoutSubtreeIfNeeded];
        NSTextView *text = view.editor;
        [text setFrameOrigin:NSZeroPoint];
        text.minSize = NSMakeSize(0,view.contentSize.height);
        [text setFrameSize:NSMakeSize(view.contentSize.width,MAX(view.contentSize.height,text.frame.size.height))];
        [text.layoutManager ensureLayoutForTextContainer:text.textContainer];
        [text scrollRangeToVisible:text.selectedRange];
    }
    if (view.hidden) view.hidden = NO;
    NSColor *color = [NSColor colorWithSRGBRed:((rgb>>16)&255)/255. green:((rgb>>8)&255)/255. blue:(rgb&255)/255. alpha:1];
    if (![view.editor.textColor isEqual:color]) {
        view.editor.textColor = color;
        view.editor.insertionPointColor = color;
    }
    // AppKit can synchronously invalidate the Metal host when changing
    // first responder. Finish GPUI's display callback before requesting focus.
    if (focus && !duk_focused(view)) dispatch_async(dispatch_get_main_queue(), ^{
        if (view.window && !view.hidden) [view.window makeFirstResponder:view.editor];
    });
}
const char *duk_get(DukComposer *view) { return view.editor.string.UTF8String; }
void duk_set(DukComposer *view,const char *bytes,size_t len) {
    view.editor.string = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
    view.editor.selectedRange = NSMakeRange(view.editor.string.length,0);
    [view.editor scrollRangeToVisible:view.editor.selectedRange];
    [view.history removeAllActions];
    view.command = 0;
}

#if STUDIO_TEST
void duk_filter_test(DukComposer *view) {
    dispatch_async(dispatch_get_main_queue(), ^{
        for (int i=0;i<2;i++) {
            [NSApp sendEvent:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                windowNumber:view.window.windowNumber context:nil characters:@"z"
                charactersIgnoringModifiers:@"z" isARepeat:NO keyCode:6]];
        }
    });
}
void duk_pointer(DukComposer *view, double x, double y, int kind) {
    if (kind < 0 || kind > 2) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *window = view.window;
        NSPoint point = NSMakePoint(x, view.superview.bounds.size.height-y);
        NSEventType types[] = {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseDragged, NSEventTypeLeftMouseUp};
        [NSApp sendEvent:[NSEvent mouseEventWithType:types[kind]
                location:point modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime
                windowNumber:window.windowNumber context:nil eventNumber:1 clickCount:1 pressure:1]];
    });
}
// Only invoked from the synthetic review fixture. Never use the system clipboard.
void duk_exercise(DukComposer *view) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSTextView *text = view.editor;
        NSString *original = [text.string copy];
        NSWindow *window = view.window;
        void (^key)(NSString *,unsigned short,NSEventModifierFlags) = ^(NSString *s,unsigned short code,NSEventModifierFlags flags){
            [NSApp sendEvent:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil characters:s charactersIgnoringModifiers:s isARepeat:NO keyCode:code]];
        };
        NSCAssert(text.visibleRect.origin.y > 0, @"long draft must scroll");
        duk_blur(view,false);
        NSEvent *(^mouse)(NSEventType,CGFloat) = ^(NSEventType type,CGFloat x){
            NSPoint p = [view convertPoint:NSMakePoint(x,view.bounds.size.height/2) toView:nil];
            return [NSEvent mouseEventWithType:type location:p modifierFlags:0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil eventNumber:1 clickCount:1 pressure:1];
        };

        [NSApp sendEvent:mouse(NSEventTypeLeftMouseDown,20)];
        NSCAssert(duk_focused(view) && text.selectedRange.location < original.length, @"click positions caret");
        for(int i=1;i<=6;i++) [NSApp sendEvent:mouse(i==6?NSEventTypeLeftMouseUp:NSEventTypeLeftMouseDragged,20+20*i)];
        NSCAssert(duk_focused(view) && text.selectedRange.length>0, @"mouse focus and drag");
        NSRange range = text.selectedRange;
        key(@"k",40,0);
        NSCAssert([text.string isEqual:[original stringByReplacingCharactersInRange:range withString:@"k"]], @"replace selection");
        [text breakUndoCoalescing];
        key(@"a",0,NSEventModifierFlagCommand);
        NSCAssert(text.selectedRange.length == text.string.length, @"select all");
        key(@"\x7f",51,0);
        NSCAssert(!text.string.length, @"delete");
        key(@"z",6,NSEventModifierFlagCommand);
        if (![text.string isEqual:original]) key(@"z",6,NSEventModifierFlagCommand);
        NSCAssert([text.string isEqual:original], @"restore draft");
        NSLog(@"Composer OK: scroll, focus, drag, replace, select all, delete, undo");
    });
}
#endif

#if STUDIO_TEST
static bool finished;
bool duk_typing_done(void) { return finished; }
void duk_typing_test(DukComposer *view) {
    NSTextView *text = view.editor;
    layoutCount = 0;
    __block int count = 0;
    __block double previous = NSProcessInfo.processInfo.systemUptime, worst = 0;
    double start = previous;
    uint64_t cpu = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID);
    double interval = getenv("DUKCUT_TYPING_BURST") ? 0.012 : 0.06;
    [NSTimer scheduledTimerWithTimeInterval:interval repeats:YES block:^(NSTimer *timer){
        double now = NSProcessInfo.processInfo.systemUptime;
        worst = MAX(worst,now-previous);
        previous = now;
        if (count < 250) {
            NSString *s = (++count % 7 == 0) ? @" " : @"w";
            [NSApp sendEvent:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0 timestamp:now windowNumber:view.window.windowNumber context:nil characters:s charactersIgnoringModifiers:s isARepeat:NO keyCode:13]];
            return;
        }
        [timer invalidate];
        double used=(clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)-cpu)/1e9;
        NSRect caret=[text firstRectForCharacterRange:text.selectedRange actualRange:NULL];
        caret.size.width=1;
        NSRect viewport=[view.window convertRectToScreen:[view convertRect:view.bounds toView:nil]];
        fprintf(stderr,"typing len=%lu cpu=%.1f%% maxInterval=%.1fms visible=%s doc=%s caretInside=%d\n", text.string.length,100*used/(now-start),1000*worst,NSStringFromRect(text.visibleRect).UTF8String,NSStringFromRect(text.frame).UTF8String,NSContainsRect(viewport,caret));
        fprintf(stderr,"GPUI layouts while typing=%d\n",layoutCount);
        NSCAssert(NSEqualPoints(text.frame.origin,NSZeroPoint),@"document origin must stay aligned with clip view");
        NSCAssert(NSContainsRect(viewport,caret) && text.selectedRange.location==250,@"cursor outside viewport");
        CGFloat bottom=text.visibleRect.origin.y;
        NSPoint p=[view convertPoint:NSMakePoint(50,30) toView:nil];
        NSView *hit=[view.window.contentView hitTest:p];
        CGEventRef cg=CGEventCreateScrollWheelEvent(NULL,kCGScrollEventUnitPixel,1,70);
        [hit scrollWheel:[NSEvent eventWithCGEvent:cg]];
        CFRelease(cg);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,300*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
            fprintf(stderr,"wheel target=%s before=%.1f after=%.1f\n",object_getClassName(hit),bottom,text.visibleRect.origin.y);
            NSCAssert(text.visibleRect.origin.y < bottom,@"wheel did not move");
            [text insertText:@"!" replacementRange:text.selectedRange];
            NSCAssert(text.visibleRect.origin.y >= bottom-1 && [text.string hasSuffix:@"!"],@"editing should reveal the end");
            NSString *draft = [text.string copy];
            NSString *extra = [@"Una línea larga con acentos y 🎬.\n" stringByPaddingToLength:4096 withString:@"Texto adicional para revisar.\n" startingAtIndex:0];
            [text insertText:extra replacementRange:text.selectedRange];
            NSCAssert(text.visibleRect.origin.y > 5*viewport.size.height,@"long paste did not scroll");
            [text scrollRangeToVisible:NSMakeRange(0,0)];
            NSCAssert(text.visibleRect.origin.y < 1,@"failed to reach first line");
            [text insertText:@"" replacementRange:NSMakeRange(draft.length,extra.length)];
            NSCAssert([text.string isEqual:draft],@"lost draft");
            finished=true;
        });
    }];
}
#endif
