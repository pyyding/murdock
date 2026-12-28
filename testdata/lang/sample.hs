module Acme.Invoice (Invoice (..), total) where

-- | An invoice.
data Invoice = Invoice {name :: String, net :: Int}

total :: Int -> Invoice -> Int
total tax i = net i + net i * tax `div` 100
