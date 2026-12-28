// Where the invoices are kept.
param location string = resourceGroup().location

resource store 'Microsoft.Storage/storageAccounts@2023-01-01' = {
  name: 'acmeinvoices'
  location: location
  kind: 'StorageV2'
}

output id string = store.id
