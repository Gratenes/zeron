package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SelectionStateTest {
    @Test fun longPressSelectsAndLastToggleLeaves() {
        val s = SelectionState()
        s.begin("a")
        assertTrue(s.active)
        s.toggle("b")
        assertEquals(setOf("a", "b"), s.ids)
        s.toggle("a")
        s.toggle("b")
        assertFalse(s.active)
    }

    @Test fun startHasNothingPicked() {
        val s = SelectionState()
        s.start()
        assertTrue(s.active)
        assertEquals(0, s.count)
    }

    @Test fun selectAllTogglesAGroup() {
        val s = SelectionState()
        s.begin("a")
        s.toggleAll(listOf("a", "b", "c"))
        assertEquals(setOf("a", "b", "c"), s.ids)
        s.toggleAll(listOf("a", "b", "c"))
        assertFalse(s.active)
    }

    @Test fun retainDropsRowsThatLeft() {
        val s = SelectionState()
        s.begin("a")
        s.toggle("b")
        s.retain(setOf("b", "c"))
        assertEquals(setOf("b"), s.ids)
        assertTrue(s.active)
    }
}
