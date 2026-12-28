import SwiftUI

extension View {
  func withAppRouter() -> some View {
    navigationDestination(for: RouterDestination.self) { destination in
      switch destination {
      case .accountDetail(let id):
        AccountDetailView(accountId: id)
      case .blockedAccounts:
        AccountsListView(mode: .blocked)
      }
    }
  }

  func withSheets(sheet: Binding<SheetDestination?>) -> some View {
    self.sheet(item: sheet) { sheet in
      switch sheet {
      case .settings:
        SettingsView()
      }
    }
  }
}

func notARouter(mode: Mode) {
  switch mode {
  case .compact: break
  }
}
