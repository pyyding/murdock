package acme.billing

/** An invoice. */
final case class Invoice(id: String, net: BigDecimal = 0) {
  def total(tax: Int): BigDecimal = net * (1 + tax / 100.0)
}

object Invoice {
  val empty = Invoice("none")
}
