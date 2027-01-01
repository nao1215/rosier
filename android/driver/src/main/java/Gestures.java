package dev.rosier.screens;

import android.app.Instrumentation;
import android.app.UiAutomation;
import android.graphics.Bitmap;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import java.util.function.Predicate;

// Run outside Rosier so attaching instrumentation does not restart the activity.
public final class Gestures extends Instrumentation {
    private String step;

    @Override public void onCreate(Bundle args) {
        step = args.getString("step");
        start();
    }

    @Override public void onStart() {
        UiAutomation ui = getUiAutomation();
        try {
            switch (step) {
                case "open" -> click(ui, "夕日 0001");
                case "close" -> click(ui, "閉じる");
                case "pinch" -> pinch(ui);
                case "scrolled" -> checkScroll(ui);
                default -> throw new AssertionError(step);
            }
        } catch (AssertionError e) {
            // Thrown out of here, it ends the process, and am instrument says only that it
            // crashed. The reason goes in the result instead.
            Bundle failed = new Bundle();
            failed.putString("failed", step + ": " + e.getMessage());
            finish(0, failed);
            return;
        }
        finish(1, new Bundle());
    }

    private AccessibilityNodeInfo find(AccessibilityNodeInfo node, Predicate<String> match) {
        if (node == null) return null;
        if (match.test(String.valueOf(node.getContentDescription()))
                || match.test(String.valueOf(node.getText()))) return node;
        for (int i = 0; i < node.getChildCount(); ++i) {
            AccessibilityNodeInfo found = find(node.getChild(i), match);
            if (found != null) return found;
        }
        return null;
    }

    private void click(UiAutomation ui, String label) {
        long deadline = SystemClock.uptimeMillis() + 5000;
        do {
            AccessibilityNodeInfo button = find(ui.getRootInActiveWindow(), label::equals);
            if (button != null && button.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return;
            SystemClock.sleep(100);
        } while (SystemClock.uptimeMillis() < deadline);
        throw new AssertionError("Missing accessible action for " + label);
    }

    // Fling distance varies. Save the rendered query and rows for this run,
    // excluding the same 36 px system bars as the portrait kago shots.
    private Bitmap content(UiAutomation ui) {
        return Bitmap.createBitmap(ui.takeScreenshot(), 0, 36, 540, 828);
    }

    private void checkScroll(UiAutomation ui) {
        long deadline = SystemClock.uptimeMillis() + 5000;
        AccessibilityNodeInfo root, tile;
        do {
            SystemClock.sleep(100);
            root = ui.getRootInActiveWindow();
            tile = find(root, text -> text.startsWith("夕日 "));
        } while (tile == null && SystemClock.uptimeMillis() < deadline);
        if (find(root, "夕日 0001"::equals) != null) throw new AssertionError("Drag left the first tile visible");
        Bitmap before = content(ui);
        // Tap a visible photo via its accessibility action, even for a partially scrolled row.
        if (tile == null || !tile.performAction(AccessibilityNodeInfo.ACTION_CLICK)) {
            throw new AssertionError("No sunset tile after drag");
        }
        click(ui, "閉じる");
        deadline = SystemClock.uptimeMillis() + 5000;
        do {
            SystemClock.sleep(200);
            if (find(ui.getRootInActiveWindow(), "閉じる"::equals) == null && before.sameAs(content(ui))) return;
        } while (SystemClock.uptimeMillis() < deadline);
        throw new AssertionError("Query or scroll position changed");
    }

    private void pinch(UiAutomation ui) {
        long start = SystemClock.uptimeMillis();
        MotionEvent.PointerProperties[] fingers = new MotionEvent.PointerProperties[2];
        MotionEvent.PointerCoords[] points = new MotionEvent.PointerCoords[2];
        for (int i = 0; i < 2; ++i) {
            fingers[i] = new MotionEvent.PointerProperties();
            fingers[i].id = i;
            fingers[i].toolType = MotionEvent.TOOL_TYPE_FINGER;
            points[i] = new MotionEvent.PointerCoords();
            points[i].pressure = 1;
            points[i].y = 450;
            points[i].x = 200 + i * 140;
        }
        int second = 1 << MotionEvent.ACTION_POINTER_INDEX_SHIFT;
        for (int action : new int[]{MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN | second,
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_POINTER_UP | second, MotionEvent.ACTION_UP}) {
            if (action == MotionEvent.ACTION_MOVE) {
                points[0].x -= 80;
                points[1].x += 80;
            }
            int count = (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_UP) ? 1 : 2;
            MotionEvent event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, count,
                    fingers, points, 0, 0, 1, 1, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0);
            if (!ui.injectInputEvent(event, true)) throw new AssertionError("Touch failed");
            event.recycle();
            SystemClock.sleep(30);
        }
    }
}
