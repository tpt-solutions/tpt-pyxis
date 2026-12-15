// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
package tpt.pyxis.sign;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.security.KeyStore;
import java.security.SecureRandom;
import java.util.Arrays;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

import tpt.pyxis.Pyxis;

/**
 * Ed25519 device key, sealed at rest under an AES-GCM key held in the Android Keystore.
 *
 * <p>The 32-byte seed is generated on first use, encrypted with the Keystore wrapping key (which
 * cannot be exported), and stored as {@code <files>/device-ed25519.seed.enc}. Each signature
 * decrypts the seed, signs with the pyxis-core Ed25519 code over the bridge, and wipes the seed.
 *
 * <p>Why not a Keystore-held Ed25519 key: on the API 35 emulator the Keystore has no Ed25519 key
 * type (its generator produces EC keys), so the private key cannot stay inside the Keystore there.
 * The seed is protected at rest by the Keystore, but it is in app memory during each signature.
 * See mobile/android/README.md.
 *
 * <p>Works on Android 6.0 (API 23) and later.
 */
public final class KeystoreSigner implements DeviceSigner {

    static final String WRAP_ALIAS = "pyxis.device.wrap.v1";
    static final String SEED_FILE = "device-ed25519.seed.enc";

    private static final String CIPHER = "AES/GCM/NoPadding";
    private static final int GCM_TAG_BITS = 128;
    private static final int IV_LEN = 12;
    private static final int SEED_LEN = 32;

    private final File sealedSeed;
    private final SecretKey wrappingKey;
    private final byte[] publicKey;

    private KeystoreSigner(File sealedSeed, SecretKey wrappingKey, byte[] publicKey) {
        this.sealedSeed = sealedSeed;
        this.wrappingKey = wrappingKey;
        this.publicKey = publicKey;
    }

    /**
     * Loads the device key from {@code dir}, creating it on first use.
     *
     * @param dir a private directory, such as the app's files directory
     */
    public static KeystoreSigner loadOrCreate(File dir) throws Exception {
        SecretKey wrap = wrappingKey();
        File file = new File(dir, SEED_FILE);
        if (!file.exists()) {
            byte[] seed = new byte[SEED_LEN];
            try {
                new SecureRandom().nextBytes(seed);
                writeSealed(file, wrap, seed);
            } finally {
                Arrays.fill(seed, (byte) 0);
            }
        }
        byte[] seed = unseal(file, wrap);
        byte[] pub;
        try {
            pub = Pyxis.ed25519PublicKey(seed);
        } finally {
            Arrays.fill(seed, (byte) 0);
        }
        return new KeystoreSigner(file, wrap, pub);
    }

    @Override
    public byte[] publicKey() {
        return publicKey.clone();
    }

    @Override
    public byte[] sign(byte[] message) throws Exception {
        byte[] seed = unseal(sealedSeed, wrappingKey);
        try {
            return Pyxis.ed25519Sign(seed, message);
        } finally {
            Arrays.fill(seed, (byte) 0);
        }
    }

    /** The Keystore AES-256 key that wraps the seed. Created on first use. */
    private static SecretKey wrappingKey() throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (!ks.containsAlias(WRAP_ALIAS)) {
            KeyGenerator gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
            gen.init(new KeyGenParameterSpec.Builder(WRAP_ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build());
            gen.generateKey();
        }
        SecretKey key = (SecretKey) ks.getKey(WRAP_ALIAS, null);
        if (key == null) {
            throw new IllegalStateException("Keystore wrapping key is missing");
        }
        return key;
    }

    /** Writes iv || ciphertext to a temporary file, syncs it, then renames it into place. */
    private static void writeSealed(File file, SecretKey wrap, byte[] seed) throws Exception {
        Cipher c = Cipher.getInstance(CIPHER);
        c.init(Cipher.ENCRYPT_MODE, wrap);
        byte[] iv = c.getIV();
        byte[] ct = c.doFinal(seed);
        if (iv.length != IV_LEN) {
            throw new IllegalStateException("unexpected GCM IV length " + iv.length);
        }
        File tmp = new File(file.getParentFile(), file.getName() + ".tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            out.write(iv);
            out.write(ct);
            out.getFD().sync();
        }
        if (!tmp.renameTo(file)) {
            throw new IOException("cannot move key file into place: " + file);
        }
    }

    /** Reads and decrypts the seed. The caller must wipe the returned array. */
    private static byte[] unseal(File file, SecretKey wrap) throws Exception {
        byte[] blob = readAll(file);
        if (blob.length != IV_LEN + SEED_LEN + GCM_TAG_BITS / 8) {
            throw new IllegalStateException("sealed seed has the wrong length: " + blob.length);
        }
        Cipher c = Cipher.getInstance(CIPHER);
        c.init(Cipher.DECRYPT_MODE, wrap, new GCMParameterSpec(GCM_TAG_BITS, blob, 0, IV_LEN));
        return c.doFinal(blob, IV_LEN, blob.length - IV_LEN);
    }

    private static byte[] readAll(File file) throws IOException {
        byte[] buf = new byte[(int) file.length()];
        try (InputStream in = new FileInputStream(file)) {
            int off = 0;
            while (off < buf.length) {
                int n = in.read(buf, off, buf.length - off);
                if (n < 0) {
                    break;
                }
                off += n;
            }
            if (off != buf.length) {
                throw new IOException("short read on " + file);
            }
        }
        return buf;
    }
}
