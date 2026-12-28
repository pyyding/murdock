import 'dart:math';

/// An invoice.
class Invoice extends Object {
  final String id;
  final double net;
  const Invoice(this.id, {this.net = 0});

  double total([int tax = 20]) => net * (1 + tax / 100);
}
