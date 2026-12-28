#import <Foundation/Foundation.h>

// An invoice.
@interface Invoice : NSObject
@property (nonatomic, copy) NSString *identifier;
- (double)totalWithTax:(int)tax;
@end

@implementation Invoice
- (double)totalWithTax:(int)tax {
    return 100.0 * (1 + tax / 100.0);
}
@end
