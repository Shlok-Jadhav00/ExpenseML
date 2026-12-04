package com.expenseml.app

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.security.keystore.KeyInfo
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.system.Os
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.UUID
import java.security.KeyStore
import java.security.SecureRandom
import java.security.GeneralSecurityException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
internal class DatabaseRequestArgs {
    lateinit var databaseDirectory: String
    lateinit var requestJson: String
}

@InvokeArg
internal class MailtoArgs {
    lateinit var mailtoUrl: String
}

@TauriPlugin
class AndroidDatabaseKeyPlugin(private val activity: Activity) : Plugin(activity) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Command
    fun openMailtoDraft(invoke: Invoke) {
        val args = invoke.parseArgs(MailtoArgs::class.java)
        val url = args.mailtoUrl.trim()
        if (!url.startsWith("mailto:", ignoreCase = true)) {
            invoke.reject("Only mailto links are permitted.")
            return
        }
        scope.launch(Dispatchers.Main) {
            try {
                val intent = Intent(Intent.ACTION_SENDTO, Uri.parse(url))
                activity.startActivity(intent)
                invoke.resolve(JSObject().apply { put("opened", true) })
            } catch (_: ActivityNotFoundException) {
                invoke.reject("No email app is installed on this device. Please use Copy Message instead.")
            } catch (_: Exception) {
                invoke.reject("Could not open an email app. Please use Copy Message instead.")
            }
        }
    }

    @Command
    fun executeDatabaseRequest(invoke: Invoke) {
        val args = invoke.parseArgs(DatabaseRequestArgs::class.java)
        scope.launch {
            val reply = try {
                synchronized(operationLock) {
                    executeRequest(args.databaseDirectory, args.requestJson)
                }
            } catch (failure: DatabaseProtectionFailure) {
                errorReply(failure.publicMessage)
            } catch (_: GeneralSecurityException) {
                errorReply(DATABASE_KEY_UNAVAILABLE)
            } catch (_: IOException) {
                errorReply(DATABASE_INITIALIZATION_FAILED)
            } catch (_: JSONException) {
                errorReply(DATABASE_INITIALIZATION_FAILED)
            }
            val finalReply = try {
                if (reply.opt("error") == null &&
                    JSONObject(args.requestJson).optString("operation") == OPERATION_EXPORT_TRANSACTIONS
                ) {
                    val csv = reply.opt("result") as? String
                        ?: throw DatabaseProtectionFailure(DATABASE_INITIALIZATION_FAILED)
                    shareTransactionsCsv(csv)
                }
                reply
            } catch (failure: DatabaseProtectionFailure) {
                errorReply(failure.publicMessage)
            } catch (_: IOException) {
                errorReply(DATABASE_INITIALIZATION_FAILED)
            } catch (_: JSONException) {
                errorReply(DATABASE_INVALID_REQUEST)
            }
            invoke.resolve(finalReply)
        }
    }

    private fun executeRequest(databaseDirectory: String, requestJson: String): JSObject {
        val request = parseAndValidateRequest(requestJson)
        val isInitialization = request.optString("operation") == OPERATION_INITIALIZE
        val directory = resolveApplicationDirectory(databaseDirectory, isInitialization)
        val databaseFile = File(directory, DATABASE_FILE)
        val protectedKeyFile = File(directory, KEY_FILE)
        val loadedKey = loadOrCreateDatabaseKey(
            databaseFile,
            protectedKeyFile,
            allowCreation = isInitialization
        )

        return try {
            if (isInitialization) {
                request.put("database_creation_authorized", loadedKey.createdNew)
            }
            val rawReply = nativeDatabaseRequest(
                request.toString(),
                loadedKey.bytes,
                directory.absolutePath
            )
            val nativeReply = JSONObject(rawReply)
            val reply = JSObject()
            val result = nativeReply.optJSONObject("result")
            if (isInitialization && nativeReply.opt("error") == JSONObject.NULL) {
                result?.put("keystore_security_level", getKeystoreSecurityLevel())
            }
            reply.put("result", result ?: nativeReply.opt("result"))
            val error = nativeReply.opt("error")
            if (error != null && error != JSONObject.NULL) {
                reply.put("error", error)
            }
            reply
        } finally {
            loadedKey.bytes.fill(0)
        }
    }

    private fun parseAndValidateRequest(requestJson: String): JSONObject {
        val request = try {
            JSONObject(requestJson)
        } catch (_: JSONException) {
            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
        when (request.optString("operation")) {
            OPERATION_INITIALIZE, OPERATION_LIST -> Unit
            OPERATION_ADD -> {
                requireString(request, "description")
                requirePositiveInteger(request, "amount_paise")
                requireString(request, "category")
            }
            OPERATION_UPDATE -> {
                requirePositiveInteger(request, "id")
                requireString(request, "description")
                requirePositiveInteger(request, "amount_paise")
                requireString(request, "category")
            }
            OPERATION_DELETE -> requirePositiveInteger(request, "id")
            OPERATION_CREATE_TRANSACTION -> {
                validateTransaction(request)
                requireString(request, "request_id")
                if (!REQUEST_ID_PATTERN.matches(request.getString("request_id"))) {
                    throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
                }
            }
            OPERATION_UPDATE_TRANSACTION -> {
                requirePositiveInteger(request, "id")
                validateTransaction(request)
            }
            OPERATION_ANALYZE_EXPENSE -> {
                requirePositiveInteger(request, "amount_paise")
                requireString(request, "category")
                requireString(request, "as_of_date")
            }
            OPERATION_FORECAST -> {
                requireString(request, "prediction_date")
                requireString(request, "as_of_date")
            }
            OPERATION_CASHFLOW_FORECAST -> requireString(request, "forecast_date")
            OPERATION_DASHBOARD_SUMMARY -> requireString(request, "as_of_date")
            OPERATION_LIST_TRANSACTIONS -> {
                val categories = request.opt("categories")
                if (categories != null && categories != JSONObject.NULL) {
                    val categoryArray = request.optJSONArray("categories")
                        ?: throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
                    for (index in 0 until categoryArray.length()) {
                        if (categoryArray.opt(index) !is String) {
                            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
                        }
                    }
                }
                requireOptionalString(request, "category")
                requireOptionalString(request, "type")
                requireOptionalString(request, "account")
                requireOptionalString(request, "search")
                if (request.optString("search").length > MAX_SEARCH_LENGTH) {
                    throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
                }
                if (request.has("limit") && request.opt("limit") != JSONObject.NULL) {
                    requirePositiveInteger(request, "limit")
                    if (request.getLong("limit") > MAX_TRANSACTION_LIMIT.toLong()) {
                        throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
                    }
                }
                if (request.has("offset") && request.opt("offset") != JSONObject.NULL) {
                    requireNonNegativeInteger(request, "offset")
                }
            }
            OPERATION_CATEGORY_SUMMARY -> Unit
            OPERATION_EXPORT_TRANSACTIONS -> Unit
            OPERATION_DELETE_TRANSACTION -> requirePositiveInteger(request, "id")
            else -> throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
        return request
    }

    private suspend fun shareTransactionsCsv(csv: String) {
        val exportDirectory = File(activity.cacheDir, TRANSACTION_EXPORT_DIRECTORY)
        if (!exportDirectory.exists() && !exportDirectory.mkdirs()) {
            throw IOException(DATABASE_INITIALIZATION_FAILED)
        }
        val expiration = System.currentTimeMillis() - TRANSACTION_EXPORT_MAX_AGE_MS
        exportDirectory.listFiles()?.forEach { file ->
            if (file.isFile && file.lastModified() < expiration) {
                file.delete()
            }
        }
        val exportFile = File(exportDirectory, "transactions-${UUID.randomUUID()}.csv")
        try {
            FileOutputStream(exportFile).use { output ->
                output.write(csv.toByteArray(Charsets.UTF_8))
                output.fd.sync()
            }
            val contentUri = FileProvider.getUriForFile(
                activity,
                "${activity.packageName}.fileprovider",
                exportFile
            )
            val sendIntent = Intent(Intent.ACTION_SEND).apply {
                type = "text/csv"
                putExtra(Intent.EXTRA_STREAM, contentUri)
                clipData = ClipData.newUri(activity.contentResolver, "ExpenseML transactions", contentUri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val chooser = Intent.createChooser(sendIntent, "Export transactions CSV")
            chooser.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            withContext(Dispatchers.Main) {
                activity.startActivity(chooser)
            }
        } catch (failure: SecurityException) {
            exportFile.delete()
            throw IOException(DATABASE_INITIALIZATION_FAILED, failure)
        } catch (failure: ActivityNotFoundException) {
            exportFile.delete()
            throw IOException(DATABASE_INITIALIZATION_FAILED, failure)
        } catch (failure: IllegalArgumentException) {
            exportFile.delete()
            throw IOException(DATABASE_INITIALIZATION_FAILED, failure)
        } catch (failure: IOException) {
            exportFile.delete()
            throw failure
        }
    }

    private fun validateTransaction(request: JSONObject) {
        val transaction = request.optJSONObject("transaction")
            ?: throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        requireString(transaction, "date")
        requireString(transaction, "name")
        requirePositiveNumber(transaction, "amount")
        requireString(transaction, "account")
        if (transaction.optString("type") !in TRANSACTION_TYPES) {
            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
        requireOptionalString(transaction, "category")
        requireOptionalString(transaction, "to_account")
        requireOptionalString(transaction, "note")
    }

    private fun requireString(request: JSONObject, field: String) {
        if (request.opt(field) !is String) {
            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
    }

    private fun requirePositiveInteger(request: JSONObject, field: String) {
        val value = request.opt(field)
        if (value !is Number ||
            !value.toDouble().isFinite() ||
            value.toDouble() <= 0 ||
            value.toDouble() % 1.0 != 0.0
        ) {
            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
    }

    private fun requirePositiveNumber(request: JSONObject, field: String) {
        val value = request.opt(field)
        if (value !is Number ||
            !value.toDouble().isFinite() ||
            value.toDouble() <= 0
        ) {
            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
    }

    private fun requireNonNegativeInteger(request: JSONObject, field: String) {
        val value = request.opt(field)
        if (value !is Number ||
            !value.toDouble().isFinite() ||
            value.toDouble() < 0 ||
            value.toDouble() % 1.0 != 0.0
        ) {
            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
    }

    private fun requireOptionalString(request: JSONObject, field: String) {
        val value = request.opt(field)
        if (value != null && value != JSONObject.NULL && value !is String) {
            throw DatabaseProtectionFailure(DATABASE_INVALID_REQUEST)
        }
    }

    private fun resolveApplicationDirectory(requestedPath: String, createIfMissing: Boolean): File {
        val appDataDirectory = File(activity.applicationInfo.dataDir).canonicalFile
        val directory = File(requestedPath).canonicalFile
        val appDataPath = appDataDirectory.path
        if (directory.path != appDataPath &&
            !directory.path.startsWith(appDataPath + File.separator)
        ) {
            throw DatabaseProtectionFailure(DATABASE_INITIALIZATION_FAILED)
        }
        if (!directory.exists() && createIfMissing && !directory.mkdirs()) {
            throw DatabaseProtectionFailure(DATABASE_INITIALIZATION_FAILED)
        }
        return directory
    }

    private data class LoadedDatabaseKey(val bytes: ByteArray, val createdNew: Boolean)

    private fun loadOrCreateDatabaseKey(
        databaseFile: File,
        protectedKeyFile: File,
        allowCreation: Boolean
    ): LoadedDatabaseKey {
        return when {
            databaseFile.exists() && protectedKeyFile.exists() ->
                LoadedDatabaseKey(decryptDatabaseKey(protectedKeyFile), createdNew = false)
            databaseFile.exists() ->
                throw DatabaseProtectionFailure(DATABASE_KEY_MISSING)
            protectedKeyFile.exists() ->
                throw DatabaseProtectionFailure(DATABASE_PAIR_MISSING)
            !allowCreation ->
                throw DatabaseProtectionFailure(DATABASE_NOT_INITIALIZED)
            else -> LoadedDatabaseKey(createDatabaseKey(protectedKeyFile), createdNew = true)
        }
    }

    private fun createDatabaseKey(protectedKeyFile: File): ByteArray {
        val databaseKey = ByteArray(KEY_LENGTH)
        try {
            SecureRandom().nextBytes(databaseKey)
            val encryptionKey = getOrCreateKeystoreKey()
            val cipher = Cipher.getInstance(CIPHER_TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, encryptionKey)
            val encryptedKey = cipher.doFinal(databaseKey)
            val protectedKey = KEY_FILE_MAGIC + cipher.iv + encryptedKey

            writeProtectedKeyFile(protectedKeyFile, protectedKey)
            return databaseKey
        } catch (failure: DatabaseProtectionFailure) {
            databaseKey.fill(0)
            throw failure
        } catch (_: GeneralSecurityException) {
            databaseKey.fill(0)
            throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
        } catch (_: IOException) {
            databaseKey.fill(0)
            throw DatabaseProtectionFailure(DATABASE_INITIALIZATION_FAILED)
        }
    }

    private fun decryptDatabaseKey(protectedKeyFile: File): ByteArray {
        try {
            val protectedKey = protectedKeyFile.readBytes()
            val headerLength = KEY_FILE_MAGIC.size + GCM_IV_LENGTH
            if (protectedKey.size <= headerLength ||
                !protectedKey.copyOfRange(0, KEY_FILE_MAGIC.size).contentEquals(KEY_FILE_MAGIC)
            ) {
                throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
            }

            val encryptionKey = getOrCreateKeystoreKey(createIfMissing = false)
            val iv = protectedKey.copyOfRange(KEY_FILE_MAGIC.size, headerLength)
            val encryptedKey = protectedKey.copyOfRange(headerLength, protectedKey.size)
            val cipher = Cipher.getInstance(CIPHER_TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, encryptionKey, GCMParameterSpec(GCM_TAG_LENGTH, iv))
            val databaseKey = cipher.doFinal(encryptedKey)
            if (databaseKey.size != KEY_LENGTH) {
                databaseKey.fill(0)
                throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
            }
            return databaseKey
        } catch (failure: DatabaseProtectionFailure) {
            throw failure
        } catch (_: GeneralSecurityException) {
            throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
        } catch (_: IOException) {
            throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
        }
    }

    private fun getOrCreateKeystoreKey(createIfMissing: Boolean = true): SecretKey {
        try {
            val keyStore = KeyStore.getInstance(ANDROID_KEY_STORE)
            keyStore.load(null)
            val existingKey = keyStore.getKey(KEY_ALIAS, null) as? SecretKey
            if (existingKey != null) {
                if (existingKey.encoded != null) {
                    throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
                }
                return existingKey
            }
            if (!createIfMissing) {
                throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
            }

            val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEY_STORE)
            generator.init(
                KeyGenParameterSpec.Builder(
                    KEY_ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
                )
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .setRandomizedEncryptionRequired(true)
                    .setUserAuthenticationRequired(false)
                    .build()
            )
            return generator.generateKey()
        } catch (failure: DatabaseProtectionFailure) {
            throw failure
        } catch (_: GeneralSecurityException) {
            throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
        } catch (_: IOException) {
            throw DatabaseProtectionFailure(DATABASE_KEY_UNAVAILABLE)
        }
    }

    private fun getKeystoreSecurityLevel(): String {
        return try {
            val key = getOrCreateKeystoreKey(createIfMissing = false)
            val factory = SecretKeyFactory.getInstance(key.algorithm, ANDROID_KEY_STORE)
            val keyInfo = factory.getKeySpec(key, KeyInfo::class.java) as KeyInfo
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
                if (keyInfo.isInsideSecureHardware) "hardware_legacy_api" else "software"
            } else {
                when (keyInfo.securityLevel) {
                    KeyProperties.SECURITY_LEVEL_SOFTWARE -> "software"
                    KeyProperties.SECURITY_LEVEL_TRUSTED_ENVIRONMENT -> "trusted_environment"
                    KeyProperties.SECURITY_LEVEL_STRONGBOX -> "strongbox"
                    else -> "unknown"
                }
            }
        } catch (_: GeneralSecurityException) {
            "unverified"
        }
    }

    private fun errorReply(message: String): JSObject =
        JSObject().apply { put("error", message) }

    private class DatabaseProtectionFailure(val publicMessage: String) : Exception()

    private external fun nativeDatabaseRequest(
        requestJson: String,
        databaseKey: ByteArray,
        databaseDirectory: String
    ): String

    companion object {
        private const val ANDROID_KEY_STORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "com.expenseml.prototype.transactions.key.v1"
        private const val CIPHER_TRANSFORMATION = "AES/GCM/NoPadding"
        private const val DATABASE_FILE = "prototype-transactions.sqlcipher"
        private const val KEY_FILE = "prototype-transactions.key.android-keystore"
        private const val KEY_LENGTH = 32
        private const val GCM_IV_LENGTH = 12
        private const val GCM_TAG_LENGTH = 128
        private const val OPERATION_INITIALIZE = "initialize"
        private const val OPERATION_LIST = "list"
        private const val OPERATION_ADD = "add"
        private const val OPERATION_UPDATE = "update"
        private const val OPERATION_DELETE = "delete"
        private const val OPERATION_CREATE_TRANSACTION = "create_transaction"
        private const val OPERATION_UPDATE_TRANSACTION = "update_transaction"
        private const val OPERATION_ANALYZE_EXPENSE = "analyze_expense"
        private const val OPERATION_FORECAST = "forecast"
        private const val OPERATION_CASHFLOW_FORECAST = "cashflow_forecast"
        private const val OPERATION_DASHBOARD_SUMMARY = "dashboard_summary"
        private const val OPERATION_EXPORT_TRANSACTIONS = "export_transactions"
        private const val OPERATION_LIST_TRANSACTIONS = "list_transactions"
        private const val OPERATION_CATEGORY_SUMMARY = "category_summary"
        private const val OPERATION_DELETE_TRANSACTION = "delete_transaction"
        private const val MAX_TRANSACTION_LIMIT = 500
        private const val MAX_SEARCH_LENGTH = 100
        private const val TRANSACTION_EXPORT_DIRECTORY = "transactions-exports"
        private const val TRANSACTION_EXPORT_MAX_AGE_MS = 24 * 60 * 60 * 1000L
        private val REQUEST_ID_PATTERN =
            Regex("^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")
        private val TRANSACTION_TYPES = setOf("expense", "income", "transfer")
        private const val DATABASE_INITIALIZATION_FAILED =
            "The encrypted prototype database could not be initialized."
        private const val DATABASE_INVALID_REQUEST =
            "The local database operation is invalid."
        private const val DATABASE_NOT_INITIALIZED =
            "Initialize the local prototype database before using transactions."
        private const val DATABASE_PAIR_MISSING =
            "The prototype database and protected key must be restored together. No replacement was created."
        private const val DATABASE_KEY_MISSING =
            "The protected database key is missing. The existing database was left unchanged."
        private const val DATABASE_KEY_UNAVAILABLE =
            "The prototype database key could not be unlocked. The existing database was left unchanged."
        private val KEY_FILE_MAGIC = byteArrayOf(0x45, 0x4D, 0x4B, 0x31)
        private val operationLock = Any()

        init {
            System.loadLibrary("app_lib")
        }
    }

}

internal fun writeProtectedKeyFile(
    target: File,
    contents: ByteArray,
    writeContents: (File, ByteArray) -> Unit = { temporary, bytes ->
        FileOutputStream(temporary).use { output ->
            output.write(bytes)
            output.fd.sync()
        }
    },
    rename: (String, String) -> Unit = { source, destination -> Os.rename(source, destination) }
) {
    val temporary = File.createTempFile("${target.name}.", ".tmp", target.parentFile)
    try {
        writeContents(temporary, contents)
        if (target.exists()) {
            throw IOException("The protected-key file already exists.")
        }
        rename(temporary.absolutePath, target.absolutePath)
    } catch (failure: Exception) {
        if (temporary.exists() && !temporary.delete()) {
            failure.addSuppressed(IOException("The temporary protected-key file could not be removed."))
        }
        if (failure is IOException) throw failure
        throw IOException("The protected-key file could not be committed atomically.", failure)
    }
}
