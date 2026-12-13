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

class CompanionTabsTest {
    @Test fun sectionsStartAfterTitleAndTabs() {
        val starts = companionSectionStarts(showTitle = true, agentRows = 3, sideChats = 2)
        // title, tabs, Agents header, 3 agents, Side chats header, 2 chats, Terminals header
        assertEquals(mapOf(CompanionSection.Agents to 2, CompanionSection.SideChats to 6, CompanionSection.Terminals to 9), starts)
    }

    @Test fun noAgentsNoAgentsTab() {
        val starts = companionSectionStarts(showTitle = false, agentRows = 0, sideChats = 0)
        // tabs, Side chats header, its empty note and two action rows, Terminals header
        assertEquals(mapOf(CompanionSection.SideChats to 1, CompanionSection.Terminals to 5), starts)
    }
}
