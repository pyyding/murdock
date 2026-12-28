-- An invoice.
local Invoice = {}

function Invoice.total(self, tax)
  if tax == nil then return self.net end
  return self.net * (1 + tax / 100)
end

return Invoice
