// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
package org.openrattle.ui.test;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.util.Log;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.WebView;

import org.json.JSONObject;
import org.json.JSONTokener;

import java.io.ByteArrayOutputStream;
import java.io.FileInputStream;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;

/** Drives the real app Activity and WebView: tap, rotate and Android back. */
public final class UiTest extends Instrumentation {
    private static final String TAG = "RattleUiTest";
    private static final String PACKAGE = "org.openrattle.ui";
    private static final String ACTIVITY = "org.openrattle.ui.MainActivity";

    private static final String COUNTER_STATE =
            "(() => {"
                    + "const b = document.querySelector('button');"
                    + "const s = b && b.querySelector('span');"
                    + "const r = b && b.getBoundingClientRect();"
                    + "return {button: b ? b.textContent : null,"
                    + " count: s ? s.textContent : null,"
                    + " x: r ? r.left + r.width / 2 : null,"
                    + " y: r ? r.top + r.height / 2 : null,"
                    + " dpr: window.devicePixelRatio};"
                    + "})()";

    private static final String ROUTE_STATE =
            "(() => {const p = document.querySelector('#route');"
                    + "return {route: p ? p.textContent : null};})()";

    private Activity activity;
    private WebView webView;
    private String mode = "counter";

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        if (arguments != null && arguments.getString("mode") != null) {
            mode = arguments.getString("mode");
        }
        start();
    }

    @Override
    public void onStart() {
        Bundle result = new Bundle();
        try {
            if ("app".equals(mode)) {
                result.putString("stream", appTest());
            } else if ("counter".equals(mode)) {
                result.putString("stream", counterTest());
            } else {
                throw new IllegalArgumentException("unknown mode: " + mode);
            }
            finish(Activity.RESULT_OK, result);
        } catch (Throwable error) {
            Log.e(TAG, "FAIL " + mode, error);
            result.putString("stream", "FAIL " + mode + ": " + error);
            finish(1, result);
        }
    }

    private String appTest() throws Exception {
        startApp();
        JSONObject before = waitCounter("0", 60000);
        check("Count 0".equals(before.optString("button")),
                "initial button text " + before.optString("button"));
        tapElement(before);
        waitCounter("1", 15000);
        tapLink("Post 42");
        waitRoute("Route /post/42", 10000);
        tapLink("Tag rust");
        waitRoute("Route /tags/rust", 10000);
        shell("input keyevent 4");
        waitRoute("Route /post/42", 10000);
        shell("input keyevent 4");
        waitRoute("Route /", 10000);
        waitCounter("1", 10000);
        shell("wm user-rotation lock 1");
        waitLandscape(true, 15000);
        waitCounter("1", 15000);
        shell("wm user-rotation lock 0");
        waitLandscape(false, 15000);
        JSONObject rotated = waitCounter("1", 15000);
        check("Count 1".equals(rotated.optString("button")),
                "button text after rotation " + rotated.optString("button"));
        return "PASS app: Count 0 -> tap -> Count 1 -> /post/42 -> /tags/rust"
                + " -> back -> /post/42 -> back -> / -> rotate -> Count 1";
    }

    private String counterTest() throws Exception {
        startApp();
        JSONObject before = waitCounter("0", 60000);
        check("Count 0".equals(before.optString("button")),
                "initial button text " + before.optString("button"));
        tapElement(before);
        JSONObject after = waitCounter("1", 15000);
        check("Count 1".equals(after.optString("button")),
                "button text after tap " + after.optString("button"));
        check(!activity.isDestroyed() && webView.isAttachedToWindow(),
                "WebView attached before rotation");
        waitLandscape(false, 5000);
        shell("wm user-rotation lock 1");
        waitLandscape(true, 15000);
        JSONObject rotated = waitCounter("1", 15000);
        check(!activity.isDestroyed() && webView.isAttachedToWindow(),
                "Activity and WebView survived rotation");
        shell("wm user-rotation lock 0");
        waitLandscape(false, 15000);
        JSONObject restored = waitCounter("1", 15000);
        check("Count 1".equals(restored.optString("button")),
                "button text after rotation " + restored.optString("button"));
        return "PASS counter: Count 0 -> tap -> Count 1 -> rotate -> Count 1";
    }

    private void startApp() throws Exception {
        Intent intent = new Intent(Intent.ACTION_MAIN);
        intent.addCategory(Intent.CATEGORY_LAUNCHER);
        intent.setClassName(PACKAGE, ACTIVITY);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        activity = startActivitySync(intent);
        final WebView[] found = new WebView[1];
        runOnMainSync(() -> found[0] = findWebView(activity.getWindow().getDecorView()));
        check(found[0] != null, "activity contains a WebView");
        webView = found[0];
        check(locateWebView() == webView, "stable WebView");
        long deadline = System.currentTimeMillis() + 15000;
        while (!activity.hasWindowFocus() && System.currentTimeMillis() < deadline) {
            SystemClock.sleep(100);
        }
        check(activity.hasWindowFocus(), "activity window has focus");
    }

    private static WebView findWebView(View view) {
        if (view instanceof WebView) {
            return (WebView) view;
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int i = 0; i < group.getChildCount(); i++) {
                WebView found = findWebView(group.getChildAt(i));
                if (found != null) {
                    return found;
                }
            }
        }
        return null;
    }

    private WebView locateWebView() {
        final WebView[] found = new WebView[1];
        runOnMainSync(() -> found[0] = findWebView(activity.getWindow().getDecorView()));
        return found[0];
    }

    private JSONObject waitCounter(String expected, long timeoutMs) throws Exception {
        long deadline = System.currentTimeMillis() + timeoutMs;
        JSONObject last = null;
        while (System.currentTimeMillis() < deadline) {
            try {
                last = evalJson(COUNTER_STATE);
                if (expected.equals(nullable(last, "count"))
                        && ("Count " + expected).equals(nullable(last, "button"))) {
                    return last;
                }
            } catch (Throwable ignored) {
                // The page is still loading or its module has not mounted yet.
            }
            SystemClock.sleep(200);
        }
        throw new AssertionError("counter did not show Count " + expected + "; last=" + last);
    }

    private void waitRoute(String expected, long timeoutMs) throws Exception {
        long deadline = System.currentTimeMillis() + timeoutMs;
        String last = null;
        while (System.currentTimeMillis() < deadline) {
            try {
                JSONObject state = evalJson(ROUTE_STATE);
                last = nullable(state, "route");
                if (expected.equals(last)) {
                    return;
                }
            } catch (Throwable ignored) {
                // The page is still loading.
            }
            SystemClock.sleep(200);
        }
        throw new AssertionError("route did not become " + expected + "; last=" + last);
    }

    private void tapLink(String text) throws Exception {
        String quoted = JSONObject.quote(text);
        JSONObject point = evalJson(
                "(() => {const a = Array.from(document.querySelectorAll('a'))"
                        + ".find(x => x.textContent === " + quoted + ");"
                        + "if (!a) return {found: false};"
                        + "const r = a.getBoundingClientRect();"
                        + "return {found: true, x: r.left + r.width / 2,"
                        + " y: r.top + r.height / 2, dpr: window.devicePixelRatio};})()");
        check(point.optBoolean("found"), "link present: " + text);
        tapElement(point);
    }

    private void tapElement(JSONObject point) throws Exception {
        double xCss = point.getDouble("x");
        double yCss = point.getDouble("y");
        double dpr = point.optDouble("dpr", 1.0);
        final int[][] location = new int[1][2];
        runOnMainSync(() -> {
            int[] xy = new int[2];
            webView.getLocationOnScreen(xy);
            location[0] = xy;
        });
        int screenX = (int) Math.round(location[0][0] + xCss * dpr);
        int screenY = (int) Math.round(location[0][1] + yCss * dpr);
        shell("input tap " + screenX + " " + screenY);
    }

    private void waitLandscape(boolean landscape, long timeoutMs) throws Exception {
        long deadline = System.currentTimeMillis() + timeoutMs;
        while (System.currentTimeMillis() < deadline) {
            final int[][] size = new int[1][2];
            runOnMainSync(() -> {
                size[0][0] = webView.getWidth();
                size[0][1] = webView.getHeight();
            });
            if ((size[0][0] > size[0][1]) == landscape && size[0][0] > 0) {
                return;
            }
            SystemClock.sleep(150);
        }
        throw new AssertionError(landscape ? "did not rotate to landscape" : "did not rotate to portrait");
    }

    private JSONObject evalJson(String expression) throws Exception {
        String raw = evalJavascript("JSON.stringify(" + expression + ")");
        if (raw == null || "null".equals(raw)) {
            return new JSONObject();
        }
        Object decoded = new JSONTokener(raw).nextValue();
        if (!(decoded instanceof String)) {
            throw new AssertionError("unexpected javascript result: " + raw);
        }
        return new JSONObject((String) decoded);
    }

    private String evalJavascript(String script) throws Exception {
        final CountDownLatch done = new CountDownLatch(1);
        final String[] result = new String[1];
        final Throwable[] failure = new Throwable[1];
        runOnMainSync(() -> {
            try {
                webView.evaluateJavascript(script, value -> {
                    result[0] = value;
                    done.countDown();
                });
            } catch (Throwable error) {
                failure[0] = error;
                done.countDown();
            }
        });
        if (!done.await(15, TimeUnit.SECONDS)) {
            throw new AssertionError("evaluateJavascript timed out");
        }
        if (failure[0] != null) {
            throw new AssertionError("evaluateJavascript failed", failure[0]);
        }
        return result[0];
    }

    private String shell(String command) throws Exception {
        ParcelFileDescriptor descriptor = getUiAutomation().executeShellCommand(command);
        try (FileInputStream input = new FileInputStream(descriptor.getFileDescriptor())) {
            ByteArrayOutputStream output = new ByteArrayOutputStream();
            byte[] buffer = new byte[4096];
            int count;
            while ((count = input.read(buffer)) > 0) {
                output.write(buffer, 0, count);
            }
            return output.toString("UTF-8");
        } finally {
            descriptor.close();
        }
    }

    private static String nullable(JSONObject object, String key) {
        return object == null || object.isNull(key) ? null : object.optString(key, null);
    }

    private static void check(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }
}
