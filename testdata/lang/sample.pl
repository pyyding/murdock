#!/usr/bin/perl
use strict;
# With tax.
sub total {
    my ($net, $tax) = @_;
    return $net * (1 + $tax / 100);
}
print total(100, 24), "\n" if @ARGV;
