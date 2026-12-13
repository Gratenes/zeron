package sh.zeron.android.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test
import sh.zeron.android.ui.testRow
import sh.zeron.android.ui.testWorkspace
import uniffi.zeron_core.SectionView

class HiddenRowsTest {
    @Test fun a_held_delete_leaves_every_list() {
        val ws = testWorkspace(
            pinned = listOf(testRow("a"), testRow("b")),
            sections = listOf(SectionView("s", "Work", false, listOf(testRow("b"), testRow("c")))),
            recent = listOf(testRow("d"), testRow("b")),
            archived = listOf(testRow("b", archived = true)),
        )
        val shown = ws.hiding(setOf("b"))
        assertEquals(listOf("a"), shown.front.pinned.map { it.id })
        assertEquals(listOf("c"), shown.front.sections.single().sessions.map { it.id })
        assertEquals(listOf("d"), shown.front.recent.map { it.id })
        assertEquals(emptyList<String>(), shown.archived.map { it.id })
    }

    @Test fun nothing_held_is_the_same_snapshot() {
        val ws = testWorkspace(recent = listOf(testRow("a")))
        assertSame(ws, ws.hiding(emptySet()))
    }

    @Test fun the_hold_outlasts_the_snackbar() {
        // SnackbarDuration.Long is 10 s: the delete must not be sent while Undo is still on screen.
        assert(UNDO_HOLD_MS > 10_000L)
    }
}
