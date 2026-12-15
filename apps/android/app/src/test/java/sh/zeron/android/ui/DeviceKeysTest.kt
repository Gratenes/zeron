package sh.zeron.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import sh.zeron.android.core.removeDeviceError

class DeviceKeysTest {
    @Test
    fun baseUrlTakesHttpsOrLocalHttpAndBlank() {
        assertNull(baseUrlProblem(""))
        assertNull(baseUrlProblem("https://gateway.example.com/v1"))
        assertNull(baseUrlProblem("http://localhost:8080"))
        assertNull(baseUrlProblem("http://127.0.0.1/anthropic"))
        assertNotNull(baseUrlProblem("http://gateway.example.com"))
        assertNotNull(baseUrlProblem("gateway.example.com"))
        assertNotNull(baseUrlProblem("https://"))
    }

    @Test
    fun removeErrorsReadAsReasons() {
        assertEquals(removeDeviceError("device_online"), removeDeviceError("InvalidArgument: device_online"))
        assertEquals("Couldn't remove it", removeDeviceError("timeout"))
    }
}
