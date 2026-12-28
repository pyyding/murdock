package com.example.bookmarks

import androidx.compose.runtime.Composable

/** What the bookmarks screen shows. */
sealed interface BookmarksUiState {
    data object Loading : BookmarksUiState
    data class Shown(val items: List<String>) : BookmarksUiState
}

class BookmarksViewModel(private val repository: Repository) {
    val state: BookmarksUiState
        get() = BookmarksUiState.Loading

    fun remove(id: String) {
        repository.remove(id)
    }

    companion object {
        const val PAGE = 20
    }
}

@Composable
fun BookmarksScreen(viewModel: BookmarksViewModel) {
    when (val s = viewModel.state) {
        BookmarksUiState.Loading -> LoadingState()
        is BookmarksUiState.Shown -> Unit
    }
}

@Composable
private fun LoadingState() {}
