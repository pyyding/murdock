import SwiftUI

/// Where a list of accounts comes from.
enum AccountsListMode {
  case followers(accountId: String)
  case blocked

  var title: String {
    switch self {
    case .followers: return "Followers"
    case .blocked: return "Blocked"
    }
  }
}

protocol Fetching {
  func fetch() async
}

@Observable final class AccountsListViewModel: Fetching {
  let mode: AccountsListMode
  var accounts: [String] = []

  init(mode: AccountsListMode) {
    self.mode = mode
  }

  func fetch() async {
    accounts = ["a", "b"]
  }
}

struct AccountsListView: View {
  @State private var viewModel: AccountsListViewModel

  var body: some View {
    List(viewModel.accounts, id: \.self) { Text($0) }
      .task { await viewModel.fetch() }
  }
}
