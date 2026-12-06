package org.taskoutpost.app

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

class SecureCredentials(context: Context, storageName: String = "outpost") : CredentialStore {
    private val preferences = context.getSharedPreferences(storageName, Context.MODE_PRIVATE)
    private val alias = "org.taskoutpost.session.$storageName"
    val server: String
        get() = preferences.getString("server", "").orEmpty()

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let {
            return it
        }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            .apply {
                init(
                    KeyGenParameterSpec.Builder(
                            alias,
                            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                        )
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                        .build()
                )
            }
            .generateKey()
    }

    override fun read(server: String): String? {
        val value = preferences.getString("credential", null) ?: return null
        return try {
            val saved = Json.decodeFromString<Map<String, String>>(value)
            if (saved["server"] != server) return null
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(
                Cipher.DECRYPT_MODE,
                key(),
                GCMParameterSpec(128, Base64.getDecoder().decode(saved.getValue("iv"))),
            )
            cipher.updateAAD(server.toByteArray(Charsets.UTF_8))
            String(
                cipher.doFinal(Base64.getDecoder().decode(saved.getValue("ciphertext"))),
                Charsets.UTF_8,
            )
        } catch (_: Exception) {
            preferences.edit().remove("credential").apply()
            null
        }
    }

    override fun write(server: String, token: String) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(server.toByteArray(Charsets.UTF_8))
        val encrypted = cipher.doFinal(token.toByteArray(Charsets.UTF_8))
        val saved =
            mapOf(
                "server" to server,
                "iv" to Base64.getEncoder().encodeToString(cipher.iv),
                "ciphertext" to Base64.getEncoder().encodeToString(encrypted),
            )
        check(preferences.edit().putString("credential", Json.encodeToString(saved)).commit()) {
            "Could not save credentials."
        }
    }

    override fun clear(server: String) {
        preferences.edit().remove("credential").apply()
    }

    override fun saveServer(server: String) {
        preferences.edit().putString("server", server).apply()
    }
}
