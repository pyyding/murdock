# What is owed.
param([string]$Path = "invoices.csv")

function Get-Total([double]$Net, [int]$Tax = 20) {
    if ($Net -le 0) { return 0 }
    return $Net * (1 + $Tax / 100)
}

Import-Csv $Path | ForEach-Object { Get-Total $_.Net }
