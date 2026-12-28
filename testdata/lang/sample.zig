const std = @import("std");

/// An invoice.
const Invoice = struct {
    net: u32 = 0,

    pub fn total(self: Invoice, tax: u32) u32 {
        return self.net + self.net * tax / 100;
    }
};
