#import <AppKit/AppKit.h>

static NSColor *rgb(CGFloat r, CGFloat g, CGFloat b, CGFloat a) {
    return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
}
static void label(NSString *text, CGFloat y, CGFloat size, CGFloat weight, NSColor *ink) {
    NSDictionary *attrs = @{NSFontAttributeName: [NSFont systemFontOfSize:size weight:weight],
                            NSForegroundColorAttributeName: ink};
    CGFloat width = [text sizeWithAttributes:attrs].width;
    [text drawAtPoint:NSMakePoint((600-width)/2,y) withAttributes:attrs];
}
int main(int argc, char **argv) {
    @autoreleasepool {
        for (NSInteger scale = 1; scale <= 2; scale++) {
            NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                pixelsWide:600*scale pixelsHigh:360*scale bitsPerSample:8 samplesPerPixel:4
                hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
            bitmap.size = NSMakeSize(600,360);
            [NSGraphicsContext saveGraphicsState];
            NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
            [rgb(0.074,0.07,0.078,1) setFill];
            NSRectFill(NSMakeRect(0,0,600,360));
            for(int i=0;i<2;i++) {
                NSPoint pt = NSMakePoint(i ? 545 : 50,370);
                NSColor *c = i ? rgb(1,.19,.59,.22) : rgb(.66,.22,1,.29);
                NSGradient *g = [[NSGradient alloc] initWithStartingColor:c endingColor:[c colorWithAlphaComponent:0]];
                [g drawFromCenter:pt radius:0 toCenter:pt radius:335 options:0];
            }
            label(@"Anemone",281,29,NSFontWeightBold,NSColor.whiteColor);
            label(@"Перетащите Anemone в папку «Программы»",43,15,NSFontWeightMedium,rgb(.91,.87,.93,1));
            NSBezierPath *arrow = [NSBezierPath bezierPath];
            arrow.lineWidth=4;
            arrow.lineCapStyle=NSLineCapStyleRound;
            arrow.lineJoinStyle=NSLineJoinStyleRound;
            [arrow moveToPoint:NSMakePoint(265,186)];
            [arrow lineToPoint:NSMakePoint(335,186)];
            [arrow moveToPoint:NSMakePoint(321,200)];
            [arrow lineToPoint:NSMakePoint(335,186)];
            [arrow lineToPoint:NSMakePoint(321,172)];
            [rgb(.95,.55,.95,1) setStroke];
            [arrow stroke];
            [NSGraphicsContext restoreGraphicsState];
            NSString *file = scale==1 ? @"target/icon-work/background.png" : @"target/icon-work/background@2x.png";
            if (![[bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:file atomically:YES])return 1;
        }
    }
    return 0;
}
