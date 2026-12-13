package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.zeron_core.ChatIndicator

class FleetTest {
    @Test fun checkoutsOfOneRepoAreOneProject() {
        val ws = testWorkspace(
            projects = listOf(
                testProject("z-mac", groupKey = "zeron", deviceName = "mac", sessions = listOf(testRow("a"), testRow("b"))),
                testProject("z-box", groupKey = "zeron", deviceName = "box", sessions = listOf(testRow("c"), testRow("kid", parentChatId = "c"))),
                testProject("edge", deviceName = "box", sessions = listOf(testRow("d"), testRow("old", archived = true))),
            ),
        )
        val projects = fleetProjects(ws)
        assertEquals(listOf("zeron", "edge"), projects.map { it.name })
        assertEquals(3, projects[0].sessions)
        assertEquals(listOf("mac", "box"), projects[0].deviceNames)
        assertEquals(1, projects[1].sessions)
    }

    @Test fun summaryCountsHostsOnline() {
        val devices = listOf(testDevice("mac"), testDevice("box", online = false), testDevice("phone", online = false, host = false, self = true))
        assertEquals("1 of 2 devices online · 3 sessions running", fleetSummary(devices, 3))
        assertEquals("1 of 2 devices online", fleetSummary(devices, 0))
    }

    @Test fun runningCountsPerDevice() {
        val rows = listOf(testRow("a", ChatIndicator.WORKING, deviceId = "mac"), testRow("b", ChatIndicator.WAITING, deviceId = "mac"), testRow("c", ChatIndicator.IDLE, deviceId = "box"))
        assertEquals(mapOf("mac" to 2), runningByDevice(rows))
    }
}
