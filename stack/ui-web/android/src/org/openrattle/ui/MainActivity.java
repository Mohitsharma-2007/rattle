// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
package org.openrattle.ui;

import android.app.Activity;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.WindowInsets;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.HashMap;
import java.util.Map;

/** One Activity that hosts an ordinary Rattle UI app in the system WebView. */
public final class MainActivity extends Activity {
    private static final String ORIGIN = "https://appassets.androidplatform.net";
    private static final String ENTRY_PATH = "/";
    private static final String START_URL = ORIGIN + ENTRY_PATH;

    private static final int OK = 200;
    private static final int FORBIDDEN = 403;
    private static final int NOT_FOUND = 404;

    /** Exact local assets this host may serve: path -> {asset, MIME type, encoding}. */
    private static final Map<String, String[]> ASSETS = new HashMap<>();

    static {
        ASSETS.put("/", new String[]{"index.html", "text/html", "utf-8"});
        ASSETS.put("/ui.js", new String[]{"ui.js", "text/javascript", "utf-8"});
        ASSETS.put("/counter.wasm", new String[]{"counter.wasm", "application/wasm", null});
        ASSETS.put("/history.js", new String[]{"history.js", "text/javascript", "utf-8"});
        ASSETS.put("/app.wasm", new String[]{"app.wasm", "application/wasm", null});
    }

    private WebView webView;

    private static boolean isLocalOrigin(Uri uri) {
        return uri != null
                && uri.isHierarchical()
                && "https".equals(uri.getScheme())
                && "appassets.androidplatform.net".equals(uri.getHost())
                && (uri.getPort() == -1 || uri.getPort() == 443)
                && uri.getUserInfo() == null;
    }

    private static boolean isAllowedAsset(Uri uri) {
        if (!isLocalOrigin(uri)
                || uri.getEncodedQuery() != null
                || uri.getEncodedFragment() != null) {
            return false;
        }
        String path = uri.getEncodedPath();
        return path != null && ASSETS.containsKey(path);
    }

    private static boolean isAllowedNavigation(Uri uri, String method) {
        return "GET".equals(method)
                && isLocalOrigin(uri)
                && uri.getEncodedQuery() == null
                && uri.getEncodedFragment() == null
                && ENTRY_PATH.equals(uri.getEncodedPath());
    }

    private static Map<String, String> headers() {
        Map<String, String> headers = new HashMap<>();
        headers.put("Cache-Control", "no-store");
        headers.put("X-Content-Type-Options", "nosniff");
        return headers;
    }

    private static WebResourceResponse emptyResponse(int status, String reason) {
        return new WebResourceResponse("text/plain", "utf-8", status, reason,
                headers(), new ByteArrayInputStream(new byte[0]));
    }

    @SuppressWarnings("deprecation")
    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        WebView.setWebContentsDebuggingEnabled(false);

        webView = new WebView(this);
        webView.setBackgroundColor(Color.WHITE);
        FrameLayout root = new FrameLayout(this);
        root.addView(webView, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT));
        root.setOnApplyWindowInsetsListener((view, insets) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
                view.setPadding(0, bars.top, 0, bars.bottom);
            } else {
                view.setPadding(0, insets.getSystemWindowInsetTop(), 0,
                        insets.getSystemWindowInsetBottom());
            }
            return insets;
        });
        setContentView(root);
        root.requestApplyInsets();

        WebSettings settings = webView.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setAllowFileAccess(false);
        settings.setAllowContentAccess(false);
        settings.setAllowFileAccessFromFileURLs(false);
        settings.setAllowUniversalAccessFromFileURLs(false);
        settings.setDomStorageEnabled(false);
        settings.setGeolocationEnabled(false);
        settings.setSupportMultipleWindows(false);
        settings.setJavaScriptCanOpenWindowsAutomatically(false);
        settings.setMediaPlaybackRequiresUserGesture(true);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);

        webView.setWebViewClient(new WebViewClient() {
            @Override
            public WebResourceResponse shouldInterceptRequest(WebView view,
                    WebResourceRequest request) {
                Uri uri = request.getUrl();
                if ("GET".equals(request.getMethod()) && isAllowedAsset(uri)) {
                    String[] asset = ASSETS.get(uri.getEncodedPath());
                    try {
                        InputStream body = getAssets().open(asset[0]);
                        return new WebResourceResponse(asset[1], asset[2], OK, "OK",
                                headers(), body);
                    } catch (IOException error) {
                        return emptyResponse(NOT_FOUND, "Not Found");
                    }
                }
                return emptyResponse(FORBIDDEN, "Forbidden");
            }

            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                return !isAllowedNavigation(request.getUrl(), request.getMethod());
            }

            @SuppressWarnings("deprecation")
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, String url) {
                Uri uri = url == null ? null : Uri.parse(url);
                return !isAllowedNavigation(uri, "GET");
            }
        });

        webView.loadUrl(START_URL);
    }

    @SuppressWarnings("deprecation")
    @Override
    public void onBackPressed() {
        if (webView != null && webView.canGoBack()) {
            webView.goBack();
        } else {
            super.onBackPressed();
        }
    }

    @Override
    protected void onDestroy() {
        if (webView != null) {
            webView.stopLoading();
            webView.destroy();
            webView = null;
        }
        super.onDestroy();
    }
}
