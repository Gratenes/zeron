package sh.zeron.android.phone

import org.junit.Assert.assertEquals
import org.junit.Test

class QueuePolicyTest {
    private val life = PhoneSendQueue_LIFETIME

    @Test fun waitsWhileThePersonIsOnThePhone() =
        assertEquals(QueuePolicy.Decision.WAIT, QueuePolicy.decide(1_000, 0, true, life))

    @Test fun goesOnceTheyAreIdle() =
        assertEquals(QueuePolicy.Decision.GO, QueuePolicy.decide(40_000, 0, false, life))

    @Test fun givesUpAfterTheTimeLimitEvenIfTheyAreStillBusy() {
        assertEquals(QueuePolicy.Decision.EXPIRED, QueuePolicy.decide(life + 1, 0, true, life))
        assertEquals(QueuePolicy.Decision.EXPIRED, QueuePolicy.decide(life + 1, 0, false, life))
        assertEquals(QueuePolicy.Decision.WAIT, QueuePolicy.decide(life, 0, true, life))
    }

    @Test fun aBusyRetryStaysQueuedAndAnythingElseFails() {
        assertEquals("queued", QueuePolicy.afterAttempt(true))
        assertEquals("failed", QueuePolicy.afterAttempt(false))
    }
}

class QueueDuplicateTest {
    @Test fun theSameTextToTheSamePersonIsTheSameRequest() {
        assertEquals(true, QueuePolicy.sameRequest("+19124240954", "Hey, are you free?", "(912) 424-0954", "  hey, are you free?  "))
        assertEquals(false, QueuePolicy.sameRequest("+19124240954", "Hey", "+19124240955", "Hey"))
        assertEquals(false, QueuePolicy.sameRequest("+19124240954", "Hey", "+19124240954", "Hey!"))
        assertEquals(false, QueuePolicy.sameRequest("", "Hey", "", "Hey"))
    }

    @Test fun aGroupIsTheSameGroupInAnyOrderButNotAnotherGroupOrAPerson() {
        assertEquals(true, QueuePolicy.sameRequest("+14045550101,+14045550102,+14045550103", "hi all", "(404) 555-0103, +14045550101,+14045550102", "Hi all"))
        assertEquals(false, QueuePolicy.sameRequest("+14045550101,+14045550102", "hi all", "+14045550101,+14045550103", "hi all"))
        assertEquals(false, QueuePolicy.sameRequest("+14045550101,+14045550102", "hi all", "+14045550101", "hi all"))
    }

    @Test fun failedAndExpiredTextsTellTheAgentNotToResend() {
        for (s in listOf("failed", "expired")) assertEquals(true, QueuePolicy.advice(s)!!.startsWith("Do NOT resend"))
        assertEquals(true, QueuePolicy.advice("queued")!!.contains("cancel"))
        assertEquals(null, QueuePolicy.advice("sent"))
    }
}

private const val PhoneSendQueue_LIFETIME = 10 * 60_000L
