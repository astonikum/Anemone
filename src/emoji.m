#import <CoreText/CoreText.h>
#import <Foundation/Foundation.h>

// Render one grapheme using the system font. No font files travel with the app.
bool render_apple_emoji(const char *utf8, unsigned char *rgba, size_t side) {
    @autoreleasepool {
        NSString *text = [NSString stringWithUTF8String:utf8];
        if (!text.length) return false;
        CTFontRef font = CTFontCreateWithName(CFSTR("Apple Color Emoji"), side * 0.82, NULL);
        NSAttributedString *value = [[NSAttributedString alloc] initWithString:text
            attributes:@{(__bridge NSString *)kCTFontAttributeName: (__bridge id)font}];
        CTLineRef line = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)value);
        CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
        CGContextRef context = CGBitmapContextCreate(rgba, side, side, 8, side * 4, space,
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
        CGRect bounds = CTLineGetImageBounds(line, context);
        if (!CGRectIsEmpty(bounds)) {
            CGContextSetTextPosition(context, side / 2.0 - CGRectGetMidX(bounds),
                                     side / 2.0 - CGRectGetMidY(bounds));
            CTLineDraw(line, context);
        }
        CGContextRelease(context);
        CGColorSpaceRelease(space);
        CFRelease(line);
        CFRelease(font);
        return !CGRectIsEmpty(bounds);
    }
}

#import <AppKit/AppKit.h>
void anemone_style_window(void) {
    for (NSWindow *window in NSApp.windows) {
        if (![window.title isEqualToString:@"Anemone"]) continue;
        window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        window.titlebarAppearsTransparent = NO;
        window.titleVisibility = NSWindowTitleVisible;
        window.opaque = YES;
        window.alphaValue = 1.0;
        window.backgroundColor = [NSColor colorWithWhite:0.085 alpha:1.0];
    }
}
