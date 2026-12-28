package com.example.bookmarks

fun EntryProviderScope<NavKey>.bookmarksEntry(navigator: Navigator) {
    entry<BookmarksNavKey> {
        BookmarksScreen(onTopicClick = navigator::navigateToTopic)
    }
}

fun NavGraphBuilder.topicGraph() {
    composable<TopicRoute> { TopicScreen() }
    composable("settings") { SettingsScreen() }
    dialog<ConfirmRoute> { ConfirmDialog() }
}
