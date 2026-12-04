package com.expenseml.app

import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AtomicProtectedKeyFileTest {
    @Test
    fun writesCompleteBlobBeforeAtomicRename() {
        withTemporaryDirectory { directory ->
            val target = File(directory, "protected-key")
            val expected = byteArrayOf(1, 2, 3, 4)

            writeProtectedKeyFile(target, expected, rename = { source, destination ->
                Files.move(File(source).toPath(), File(destination).toPath(), ATOMIC_MOVE)
            })

            assertArrayEquals(expected, target.readBytes())
            assertEqualsOnlyExpectedFile(directory, target)
        }
    }

    @Test
    fun removesPartialTemporaryFileWhenWritingFails() {
        withTemporaryDirectory { directory ->
            val target = File(directory, "protected-key")

            val failure = runCatching {
                writeProtectedKeyFile(
                    target,
                    byteArrayOf(1, 2, 3, 4),
                    writeContents = { temporary, contents ->
                        temporary.writeBytes(contents.copyOfRange(0, 2))
                        throw IOException("injected partial-write failure")
                    },
                    rename = { _, _ -> error("rename must not run after write failure") }
                )
            }.exceptionOrNull()

            assertTrue(failure is IOException)
            assertFalse(target.exists())
            assertTrue(directory.listFiles().orEmpty().isEmpty())
        }
    }

    @Test
    fun removesTemporaryFileWhenAtomicRenameFails() {
        withTemporaryDirectory { directory ->
            val target = File(directory, "protected-key")

            val failure = runCatching {
                writeProtectedKeyFile(
                    target,
                    byteArrayOf(1, 2, 3, 4),
                    rename = { _, _ -> throw IOException("injected rename failure") }
                )
            }.exceptionOrNull()

            assertTrue(failure is IOException)
            assertFalse(target.exists())
            assertTrue(directory.listFiles().orEmpty().isEmpty())
        }
    }

    private fun assertEqualsOnlyExpectedFile(directory: File, expected: File) {
        val files = directory.listFiles().orEmpty()
        assertTrue(files.size == 1 && files.single() == expected)
    }

    private fun withTemporaryDirectory(test: (File) -> Unit) {
        val directory = Files.createTempDirectory("expenseml-key-test").toFile()
        try {
            test(directory)
        } finally {
            directory.deleteRecursively()
        }
    }
}
