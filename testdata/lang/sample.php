<?php
// An invoice.
final class Invoice
{
    public function total(int $tax = 20): float
    {
        return $this->net * (1 + $tax / 100);
    }
}
