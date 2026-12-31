package io.kojira.nosnya

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The iOS Keychain counterpart: secrets (nsec, NIP-46 session, NWC connection) encrypted with an
 * AES-GCM key that never leaves the Android Keystore, stored in app-private
 * preferences. Like kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, the key is
 * bound to this device (not backed up: allowBackup is off).
 */
class SecretStore(context: Context) {
    private val prefs = context.getSharedPreferences("secrets", Context.MODE_PRIVATE)

    fun save(value: String, account: String = NSEC) {
        prefs.edit().putString(account, sealed(value)).apply()
    }

    /** Waits until it is on the disk; false when it cannot be kept or read back. */
    fun saveNow(value: String, account: String): Boolean =
        runCatching { prefs.edit().putString(account, sealed(value)).commit() && load(account) == value }.getOrDefault(false)

    private fun sealed(value: String): String {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        return Base64.encodeToString(cipher.iv + cipher.doFinal(value.toByteArray(Charsets.UTF_8)), Base64.NO_WRAP)
    }

    fun load(account: String = NSEC): String? {
        val stored = prefs.getString(account, null) ?: return null
        return runCatching {
            val sealed = Base64.decode(stored, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, sealed, 0, IV_BYTES))
            String(cipher.doFinal(sealed, IV_BYTES, sealed.size - IV_BYTES), Charsets.UTF_8)
        }.getOrNull()
    }

    /** Something is saved, whether or not `load` can read it now. */
    fun has(account: String = NSEC): Boolean = prefs.contains(account)

    fun delete(account: String = NSEC) {
        prefs.edit().remove(account).apply()
    }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (ks.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    companion object {
        const val NSEC = "nsec"
        const val NIP46 = "nip46-session"
        const val NWC = "nwc-uri"
        private const val KEYSTORE = "AndroidKeyStore"
        private const val ALIAS = "nosnya-secrets"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val IV_BYTES = 12
        private const val TAG_BITS = 128
    }
}
