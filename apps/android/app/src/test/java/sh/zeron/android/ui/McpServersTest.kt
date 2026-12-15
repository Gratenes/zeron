package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.zeron_core.McpServerInfo

class McpServersTest {
    private fun server(status: String, url: String? = null, command: String? = null, account: String? = null, error: String? = null) =
        McpServerInfo("id", "Name", "http", url, command, status, status != "disabled", "oauth", account, error)

    @Test
    fun detailReadsStatusAccountAndWhere() {
        assertEquals("Connected · acme · mcp.linear.app", mcpServerDetail(server("connected", url = "https://mcp.linear.app/", account = "acme")))
        assertEquals("Off · Runs npx", mcpServerDetail(server("disabled", command = "npx")))
        assertEquals("Token expired", mcpServerDetail(server("error", error = "Token expired")))
        assertEquals("Error", mcpServerDetail(server("error", error = " ")))
    }

    @Test
    fun problemsSortFirstAndOffLast() {
        val order = listOf("disabled", "connected", "needsAuth", "error").sortedBy(::mcpStatusRank)
        assertEquals(listOf("error", "needsAuth", "connected", "disabled"), order)
        assertEquals(McpTone.Off, mcpStatusTone("somethingNew"))
    }
}
