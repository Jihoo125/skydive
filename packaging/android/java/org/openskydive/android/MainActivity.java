package org.openskydive.android;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.SharedPreferences;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.text.InputType;
import android.util.Base64;
import android.view.Gravity;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Map;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Native Android host activity for Open Skydive.
 * Bridges Android Keystore hardware-backed AES-256-GCM key wrapping and executes the bundled
 * pure-Rust Open Skydive engine (libskydive_engine.so) directly from nativeLibraryDir.
 */
public class MainActivity extends Activity {
    private static final String KEYSTORE_PROVIDER = "AndroidKeyStore";
    private static final String KEY_ALIAS = "open_skydive_master_wrap_v1";
    private static final String PREFS_NAME = "open_skydive_keystore_bridge";
    private static final String PREF_WRAPPED_KEY = "wrapped_master_key_v1";

    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private TextView statusBadge;
    private TextView consoleView;
    private ScrollView consoleScroll;
    private EditText promptInput;
    private Button dryRunToggle;
    private boolean dryRunEnabled = false;
    private volatile Process activeProcess;
    private String cachedMasterKeyHex;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        buildUi();
        initKeystoreBridge();
        refreshStatus();
        runEngineAsync(new String[]{"--version"}, null);
    }

    @Override
    protected void onResume() {
        super.onResume();
        refreshStatus();
    }

    @Override
    protected void onDestroy() {
        stopActiveProcess();
        super.onDestroy();
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private Button makeButton(String label, int bgColor, int textColor) {
        Button btn = new Button(this);
        btn.setText(label);
        btn.setAllCaps(false);
        btn.setTextColor(textColor);
        btn.setBackgroundColor(bgColor);
        btn.setPadding(dp(12), dp(8), dp(12), dp(8));
        return btn;
    }

    private void buildUi() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Color.parseColor("#0F172A"));
        root.setPadding(dp(16), dp(18), dp(16), dp(14));

        TextView title = new TextView(this);
        title.setText("Open Skydive");
        title.setTextColor(Color.parseColor("#F8FAFC"));
        title.setTextSize(22f);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        root.addView(title);

        statusBadge = new TextView(this);
        statusBadge.setTextColor(Color.parseColor("#38BDF8"));
        statusBadge.setTextSize(12.5f);
        statusBadge.setPadding(0, dp(4), 0, dp(10));
        root.addView(statusBadge);

        // Quick actions row
        LinearLayout actionsRow = new LinearLayout(this);
        actionsRow.setOrientation(LinearLayout.HORIZONTAL);
        LinearLayout.LayoutParams btnWeight = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        btnWeight.setMargins(dp(3), 0, dp(3), dp(10));

        Button addEpBtn = makeButton("+ Endpoint", Color.parseColor("#1E293B"), Color.parseColor("#E2E8F0"));
        addEpBtn.setOnClickListener(v -> showAddEndpointDialog());
        actionsRow.addView(addEpBtn, btnWeight);

        Button epsBtn = makeButton("Endpoints", Color.parseColor("#1E293B"), Color.parseColor("#E2E8F0"));
        epsBtn.setOnClickListener(v -> runEngineAsync(new String[]{"endpoints", "list"}, null));
        actionsRow.addView(epsBtn, btnWeight);

        Button docBtn = makeButton("Doctor", Color.parseColor("#1E293B"), Color.parseColor("#E2E8F0"));
        docBtn.setOnClickListener(v -> runEngineAsync(new String[]{"doctor"}, null));
        actionsRow.addView(docBtn, btnWeight);

        Button accBtn = makeButton("Access.", Color.parseColor("#1E293B"), Color.parseColor("#38BDF8"));
        accBtn.setOnClickListener(v -> startActivity(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)));
        actionsRow.addView(accBtn, btnWeight);
        root.addView(actionsRow);

        // Natural-language command bar
        promptInput = new EditText(this);
        promptInput.setHint("Tell Open Skydive what to do on Android...");
        promptInput.setHintTextColor(Color.parseColor("#64748B"));
        promptInput.setTextColor(Color.parseColor("#F8FAFC"));
        promptInput.setBackgroundColor(Color.parseColor("#1E293B"));
        promptInput.setPadding(dp(12), dp(10), dp(12), dp(10));
        promptInput.setSingleLine(false);
        promptInput.setMaxLines(3);
        LinearLayout.LayoutParams promptLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        promptLp.setMargins(0, 0, 0, dp(8));
        root.addView(promptInput, promptLp);

        // Run / Dry-Run / Stop controls
        LinearLayout controlRow = new LinearLayout(this);
        controlRow.setOrientation(LinearLayout.HORIZONTAL);
        controlRow.setGravity(Gravity.CENTER_VERTICAL);
        LinearLayout.LayoutParams ctrlLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        ctrlLp.setMargins(dp(3), 0, dp(3), dp(10));

        Button runBtn = makeButton("Run Task", Color.parseColor("#0284C7"), Color.WHITE);
        runBtn.setTypeface(Typeface.DEFAULT_BOLD);
        runBtn.setOnClickListener(v -> launchPromptTask());
        controlRow.addView(runBtn, ctrlLp);

        dryRunToggle = makeButton("Dry Run: OFF", Color.parseColor("#334155"), Color.parseColor("#E2E8F0"));
        dryRunToggle.setOnClickListener(v -> {
            dryRunEnabled = !dryRunEnabled;
            dryRunToggle.setText(dryRunEnabled ? "Dry Run: ON" : "Dry Run: OFF");
            dryRunToggle.setBackgroundColor(dryRunEnabled
                    ? Color.parseColor("#CA8A04")
                    : Color.parseColor("#334155"));
        });
        controlRow.addView(dryRunToggle, ctrlLp);

        Button stopBtn = makeButton("STOP", Color.parseColor("#DC2626"), Color.WHITE);
        stopBtn.setTypeface(Typeface.DEFAULT_BOLD);
        stopBtn.setOnClickListener(v -> {
            stopActiveProcess();
            appendConsole("\n[EMERGENCY STOP] Cancelled active Open Skydive task.\n");
        });
        controlRow.addView(stopBtn, ctrlLp);
        root.addView(controlRow);

        // Live streaming output console
        consoleScroll = new ScrollView(this);
        consoleScroll.setBackgroundColor(Color.parseColor("#020617"));
        consoleScroll.setPadding(dp(10), dp(10), dp(10), dp(10));

        consoleView = new TextView(this);
        consoleView.setTextColor(Color.parseColor("#CBD5E1"));
        consoleView.setTextSize(12f);
        consoleView.setTypeface(Typeface.MONOSPACE);
        consoleView.setTextIsSelectable(true);
        consoleView.setText("Open Skydive Pure-Rust Android Engine ready.\n");
        consoleScroll.addView(consoleView);

        LinearLayout.LayoutParams scrollLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f);
        root.addView(consoleScroll, scrollLp);

        setContentView(root);
    }

    private void refreshStatus() {
        File bin = resolveEngineBinary();
        boolean accActive = SkydiveAccessibilityService.isRunning();
        boolean ksOk = cachedMasterKeyHex != null && cachedMasterKeyHex.length() == 64;
        String status = "Engine: " + (bin.isFile() ? "Ready" : "Missing")
                + "  •  Keystore: " + (ksOk ? "AES-256-GCM" : "Unavailable")
                + "  •  Accessibility: " + (accActive ? "Active" : "Tap Access.");
        statusBadge.setText(status);
    }

    private File resolveEngineBinary() {
        return new File(getApplicationInfo().nativeLibraryDir, "libskydive_engine.so");
    }

    private void initKeystoreBridge() {
        try {
            cachedMasterKeyHex = ensureAndroidKeystoreMasterKeyHex();
        } catch (Exception e) {
            cachedMasterKeyHex = null;
            appendConsole("[WARN] Android Keystore unavailable: " + e.getMessage() + "\n");
        }
    }

    private SecretKey getOrCreateKeystoreWrappingKey() throws Exception {
        KeyStore ks = KeyStore.getInstance(KEYSTORE_PROVIDER);
        ks.load(null);
        if (ks.containsAlias(KEY_ALIAS)) {
            return (SecretKey) ks.getKey(KEY_ALIAS, null);
        }
        KeyGenerator keyGen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER);
        KeyGenParameterSpec spec = new KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build();
        keyGen.init(spec);
        return keyGen.generateKey();
    }

    private String ensureAndroidKeystoreMasterKeyHex() throws Exception {
        SecretKey wrappingKey = getOrCreateKeystoreWrappingKey();
        SharedPreferences prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE);
        String stored = prefs.getString(PREF_WRAPPED_KEY, null);
        byte[] rawKey;
        if (stored != null && stored.contains(":")) {
            String[] parts = stored.split(":", 2);
            byte[] iv = Base64.decode(parts[0], Base64.NO_WRAP);
            byte[] ct = Base64.decode(parts[1], Base64.NO_WRAP);
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, wrappingKey, new GCMParameterSpec(128, iv));
            rawKey = cipher.doFinal(ct);
        } else {
            rawKey = new byte[32];
            new SecureRandom().nextBytes(rawKey);
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, wrappingKey);
            byte[] iv = cipher.getIV();
            byte[] ct = cipher.doFinal(rawKey);
            String encoded = Base64.encodeToString(iv, Base64.NO_WRAP)
                    + ":" + Base64.encodeToString(ct, Base64.NO_WRAP);
            prefs.edit().putString(PREF_WRAPPED_KEY, encoded).apply();
        }
        StringBuilder hex = new StringBuilder(64);
        for (byte b : rawKey) {
            hex.append(String.format("%02x", b & 0xff));
        }
        return hex.toString();
    }

    private void launchPromptTask() {
        String instruction = promptInput.getText().toString().trim();
        if (instruction.isEmpty()) {
            appendConsole("[INFO] Enter an instruction first.\n");
            return;
        }
        List<String> args = new ArrayList<>();
        args.add("run");
        if (dryRunEnabled) {
            args.add("--dry-run");
        }
        args.add(instruction);
        runEngineAsync(args.toArray(new String[0]), null);
    }

    private void showAddEndpointDialog() {
        LinearLayout layout = new LinearLayout(this);
        layout.setOrientation(LinearLayout.VERTICAL);
        layout.setPadding(dp(18), dp(10), dp(18), dp(6));

        final EditText nameField = new EditText(this);
        nameField.setHint("Endpoint Name (e.g. OpenAI)");
        layout.addView(nameField);

        final EditText urlField = new EditText(this);
        urlField.setHint("Base URL (e.g. https://api.openai.com/v1)");
        layout.addView(urlField);

        final EditText modelField = new EditText(this);
        modelField.setHint("Model ID (e.g. gpt-4.1)");
        layout.addView(modelField);

        final EditText keyField = new EditText(this);
        keyField.setHint("API Key (stored encrypted via Android Keystore)");
        keyField.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
        layout.addView(keyField);

        new AlertDialog.Builder(this)
                .setTitle("Add AI Endpoint")
                .setView(layout)
                .setPositiveButton("Save", (dialog, which) -> {
                    String name = nameField.getText().toString().trim();
                    String url = urlField.getText().toString().trim();
                    String model = modelField.getText().toString().trim();
                    String apiKey = keyField.getText().toString().trim();
                    if (name.isEmpty() || url.isEmpty() || model.isEmpty()) {
                        appendConsole("[ERROR] Name, Base URL, and Model ID are required.\n");
                        return;
                    }
                    List<String> args = new ArrayList<>();
                    args.add("endpoints");
                    args.add("add");
                    args.add("--name");
                    args.add(name);
                    args.add("--url");
                    args.add(url);
                    args.add("--model");
                    args.add(model);
                    args.add("--default");
                    Map<String, String> extraEnv = null;
                    if (!apiKey.isEmpty()) {
                        args.add("--api-key-env");
                        args.add("OPEN_SKYDIVE_INPUT_API_KEY");
                        extraEnv = Collections.singletonMap("OPEN_SKYDIVE_INPUT_API_KEY", apiKey);
                    }
                    runEngineAsync(args.toArray(new String[0]), extraEnv);
                })
                .setNegativeButton("Cancel", null)
                .show();
    }

    private void stopActiveProcess() {
        Process p = activeProcess;
        if (p != null) {
            p.destroyForcibly();
            activeProcess = null;
        }
    }

    private void runEngineAsync(final String[] args, final Map<String, String> extraEnv) {
        stopActiveProcess();
        final File engineBin = resolveEngineBinary();
        if (!engineBin.isFile()) {
            appendConsole("[ERROR] Bundled native engine missing: " + engineBin.getAbsolutePath() + "\n");
            return;
        }
        appendConsole("\n$ skydive " + String.join(" ", args) + "\n");

        new Thread(() -> {
            try {
                List<String> cmd = new ArrayList<>();
                cmd.add(engineBin.getAbsolutePath());
                Collections.addAll(cmd, args);

                ProcessBuilder pb = new ProcessBuilder(cmd);
                pb.directory(getFilesDir());
                pb.redirectErrorStream(true);
                Map<String, String> env = pb.environment();
                env.put("OPEN_SKYDIVE_DATA_DIR", getFilesDir().getAbsolutePath());
                if (cachedMasterKeyHex != null && cachedMasterKeyHex.length() == 64) {
                    env.put("OPEN_SKYDIVE_ANDROID_KEYSTORE_KEY", cachedMasterKeyHex);
                }
                if (extraEnv != null) {
                    env.putAll(extraEnv);
                }

                Process proc = pb.start();
                activeProcess = proc;

                try (BufferedReader reader = new BufferedReader(
                        new InputStreamReader(proc.getInputStream(), StandardCharsets.UTF_8))) {
                    String line;
                    while ((line = reader.readLine()) != null) {
                        appendConsole(line + "\n");
                    }
                }
                int code = proc.waitFor();
                if (activeProcess == proc) {
                    activeProcess = null;
                }
                appendConsole("[exit " + code + "]\n");
            } catch (Exception e) {
                appendConsole("[ERROR] " + e.getMessage() + "\n");
            }
        }, "skydive-engine-runner").start();
    }

    private void appendConsole(final String text) {
        mainHandler.post(() -> {
            consoleView.append(text);
            consoleScroll.post(() -> consoleScroll.fullScroll(ScrollView.FOCUS_DOWN));
        });
    }
}
