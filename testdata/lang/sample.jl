# An invoice.
struct Invoice
    id::String
    net::Float64
end

function total(i::Invoice; tax = 20)
    return i.net * (1 + tax / 100)
end
