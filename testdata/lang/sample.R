# With tax.
total <- function(net, tax = 20) {
  if (is.null(net)) return(NA)
  net * (1 + tax / 100)
}
print(total(100, tax = 24L))
