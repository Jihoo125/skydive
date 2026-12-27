package org.openskydive.android;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.GestureDescription;
import android.graphics.Path;
import android.graphics.Rect;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;

/**
 * Optional Android Accessibility Service enabling Open Skydive to inspect screen UI hierarchies
 * (with automatic password-field redaction) and dispatch user-authorized touch gestures without root.
 */
public class SkydiveAccessibilityService extends AccessibilityService {
    private static volatile SkydiveAccessibilityService instance;

    public static boolean isRunning() {
        return instance != null;
    }

    public static SkydiveAccessibilityService getInstance() {
        return instance;
    }

    @Override
    protected void onServiceConnected() {
        super.onServiceConnected();
        instance = this;
    }

    @Override
    public void onAccessibilityEvent(AccessibilityEvent event) {
        // Tree inspection is performed on-demand during agent observation steps to keep idle CPU near zero.
    }

    @Override
    public void onInterrupt() {
        // No continuous state to tear down.
    }

    @Override
    public void onDestroy() {
        if (instance == this) {
            instance = null;
        }
        super.onDestroy();
    }

    public boolean dispatchTap(float x, float y) {
        Path path = new Path();
        path.moveTo(x, y);
        GestureDescription.StrokeDescription stroke =
                new GestureDescription.StrokeDescription(path, 0, 50);
        GestureDescription gesture = new GestureDescription.Builder()
                .addStroke(stroke)
                .build();
        return dispatchGesture(gesture, null, null);
    }

    public boolean dispatchSwipe(float x1, float y1, float x2, float y2, long durationMs) {
        Path path = new Path();
        path.moveTo(x1, y1);
        path.lineTo(x2, y2);
        long safeDuration = Math.max(50L, Math.min(durationMs, 3000L));
        GestureDescription.StrokeDescription stroke =
                new GestureDescription.StrokeDescription(path, 0, safeDuration);
        GestureDescription gesture = new GestureDescription.Builder()
                .addStroke(stroke)
                .build();
        return dispatchGesture(gesture, null, null);
    }

    /**
     * Serializes the active window accessibility tree to UIAutomator-compatible XML,
     * redacting all password fields before any output leaves the service.
     */
    public String dumpActiveWindowXml() {
        AccessibilityNodeInfo root = getRootInActiveWindow();
        if (root == null) {
            return "<hierarchy rotation=\"0\"></hierarchy>";
        }
        StringBuilder sb = new StringBuilder(4096);
        sb.append("<hierarchy rotation=\"0\">");
        appendNodeXml(root, sb, 0);
        sb.append("</hierarchy>");
        return sb.toString();
    }

    private static void appendNodeXml(AccessibilityNodeInfo node, StringBuilder sb, int depth) {
        if (node == null || depth > 14) {
            return;
        }
        Rect bounds = new Rect();
        node.getBoundsInScreen(bounds);
        boolean isPassword = node.isPassword();
        String text = isPassword ? "" : safeAttr(node.getText());
        String desc = isPassword ? "" : safeAttr(node.getContentDescription());
        String cls = safeAttr(node.getClassName());
        String resId = safeAttr(node.getViewIdResourceName());

        sb.append("<node text=\"").append(text)
                .append("\" resource-id=\"").append(resId)
                .append("\" class=\"").append(cls)
                .append("\" content-desc=\"").append(desc)
                .append("\" clickable=\"").append(node.isClickable())
                .append("\" enabled=\"").append(node.isEnabled())
                .append("\" focused=\"").append(node.isFocused())
                .append("\" password=\"").append(isPassword)
                .append("\" bounds=\"[")
                .append(bounds.left).append(",").append(bounds.top)
                .append("][")
                .append(bounds.right).append(",").append(bounds.bottom)
                .append("]\">");

        int childCount = node.getChildCount();
        for (int i = 0; i < childCount; i++) {
            AccessibilityNodeInfo child = node.getChild(i);
            if (child != null) {
                appendNodeXml(child, sb, depth + 1);
            }
        }
        sb.append("</node>");
    }

    private static String safeAttr(CharSequence raw) {
        if (raw == null) {
            return "";
        }
        return raw.toString()
                .replace("&", "&amp;")
                .replace("\"", "&quot;")
                .replace("<", "&lt;")
                .replace(">", "&gt;");
    }
}
