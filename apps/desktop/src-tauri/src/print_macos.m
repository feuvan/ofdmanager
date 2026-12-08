#import <AppKit/AppKit.h>
#import <PDFKit/PDFKit.h>
#import <dispatch/dispatch.h>

@interface OFDPrintDelegate : NSObject
@property (nonatomic, copy) NSString *tempFilePath;
@end

@implementation OFDPrintDelegate
- (void)printOperationDidRun:(NSPrintOperation *)printOperation
                     success:(BOOL)success
                 contextInfo:(void *)contextInfo {
    (void)printOperation;
    (void)success;
    (void)contextInfo;
    if (self.tempFilePath.length > 0) {
        [[NSFileManager defaultManager] removeItemAtPath:self.tempFilePath error:nil];
    }
    CFRelease((__bridge CFTypeRef)self);
}
@end

/// Open the native macOS print dialog for a 1:1 mm PDF file.
/// Returns 0 if the print operation was scheduled, or a non-zero error code.
int ofd_macos_print_pdf(const char *pdf_path_utf8, const char *job_title_utf8, int delete_after) {
    if (pdf_path_utf8 == NULL) {
        return 1;
    }
    NSString *path = [NSString stringWithUTF8String:pdf_path_utf8];
    NSString *title = job_title_utf8 != NULL
        ? [NSString stringWithUTF8String:job_title_utf8]
        : @"OFD Document";

    if (path.length == 0) {
        return 1;
    }

    dispatch_async(dispatch_get_main_queue(), ^{
        @autoreleasepool {
            NSURL *url = [NSURL fileURLWithPath:path];
            PDFDocument *doc = [[PDFDocument alloc] initWithURL:url];
            if (doc == nil || doc.pageCount == 0) {
                if (delete_after) {
                    [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
                }
                return;
            }

            NSPrintInfo *printInfo = [[NSPrintInfo sharedPrintInfo] copy];
            [printInfo setTopMargin:0.0];
            [printInfo setBottomMargin:0.0];
            [printInfo setLeftMargin:0.0];
            [printInfo setRightMargin:0.0];
            [printInfo setHorizontallyCentered:YES];
            [printInfo setVerticallyCentered:YES];
            [printInfo setScalingFactor:1.0];

            // kPDFPrintPageScaleNone = 0 -> true 1:1 physical millimetre invoice printing.
            NSPrintOperation *op = [doc printOperationForPrintInfo:printInfo
                                                       scalingMode:kPDFPrintPageScaleNone
                                                        autoRotate:YES];
            if (op == nil) {
                if (delete_after) {
                    [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
                }
                return;
            }

            op.showsPrintPanel = YES;
            op.showsProgressPanel = YES;
            op.jobTitle = title;

            NSWindow *hostWindow = NSApp.keyWindow ?: NSApp.mainWindow;
            if (hostWindow != nil) {
                OFDPrintDelegate *delegate = [[OFDPrintDelegate alloc] init];
                delegate.tempFilePath = delete_after ? path : nil;
                CFRetain((__bridge CFTypeRef)delegate);
                [op runOperationModalForWindow:hostWindow
                                      delegate:delegate
                                didRunSelector:@selector(printOperationDidRun:success:contextInfo:)
                                   contextInfo:NULL];
            } else {
                [op runOperation];
                if (delete_after) {
                    [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
                }
            }
        }
    });

    return 0;
}
