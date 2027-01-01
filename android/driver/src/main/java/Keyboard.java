package dev.rosier.screens;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.inputmethodservice.InputMethodService;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

// Drive the focused editor through the system IME connection. No text is read
// from the device, and the only edits this keyboard accepts are the fixture's.
public final class Keyboard extends InputMethodService {
    private final BroadcastReceiver receiver = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) {
            EditorInfo editor = getCurrentInputEditorInfo();
            InputConnection connection = getCurrentInputConnection();
            if (editor == null || !"io.github.nao1215.rosier".equals(editor.packageName)
                    || connection == null) return;
            boolean sent = switch (intent.getStringExtra("step")) {
                case "first" -> connection.setComposingText("ゆ", 1);
                case "compose" -> connection.setComposingText("ゆうひ", 1);
                case "commit" -> connection.commitText("夕日", 1);
                default -> false;
            };
            if (sent) setResultCode(1);
        }
    };

    @Override public void onCreate() {
        super.onCreate();
        registerReceiver(receiver, new IntentFilter("dev.rosier.EDIT"),
                "android.permission.DUMP", null, RECEIVER_EXPORTED);
    }

    @Override public void onDestroy() {
        unregisterReceiver(receiver);
        super.onDestroy();
    }
}
