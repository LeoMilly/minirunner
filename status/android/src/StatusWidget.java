package app.minirunner.status;

import android.app.PendingIntent;
import android.appwidget.*;
import android.content.*;
import android.widget.RemoteViews;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import javax.net.ssl.HttpsURLConnection;
import java.io.*;
import org.json.JSONObject;

public class StatusWidget extends AppWidgetProvider {
    static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences("mini", Context.MODE_PRIVATE);
    }

    static String fetch(Context c, String host, boolean details) {
        if (!Reading.validHost(host)) return "Open the app and enter a Mac hostname ending in .ts.net";
        SharedPreferences prefs = prefs(c);
        HttpsURLConnection connection = null;
        String error = "Unreachable · runner unknown";
        try {
            connection = (HttpsURLConnection)new URL("https://" + host + "/status").openConnection();
            connection.setInstanceFollowRedirects(false);
            connection.setUseCaches(false);
            connection.setConnectTimeout(3000);
            connection.setReadTimeout(4000);
            int code = connection.getResponseCode();
            if (code == 403) error = "Access denied";
            if (code != 200) throw new IOException();
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            try (InputStream in = connection.getInputStream()) {
                byte[] chunk = new byte[1024];
                int n;
                while ((n = in.read(chunk)) > 0) {
                    if (bytes.size() + n > 8192) throw new IOException();
                    bytes.write(chunk, 0, n);
                }
            }
            JSONObject r = new JSONObject(new String(bytes.toByteArray(), StandardCharsets.UTF_8));
            long now = System.currentTimeMillis()/1000, checked = r.getLong("checked");
            if (r.getInt("version") != 1 || Math.abs(now-checked) > 90) throw new IOException();
            long sample = r.optLong("sample",0);
            String runner = Reading.runner(now, sample, r.getString("state"),
                r.optInt("busy",-1), r.optInt("free",-1));
            String body = "Load " + r.getDouble("load") + " · " + r.getInt("cores") + " cores · "
                + r.getInt("disk") + " GiB free\n" + runner;
            if (details && sample > 0 && sample <= checked && now - sample <= 120 && r.has("cpu")) {
                body += "\nCPU " + r.getInt("cpu") + "% · RAM " + r.getInt("memory") + "%"
                    + "\nLimit " + r.getInt("capacity") + "/" + r.getInt("maximum")
                    + (r.has("idle") ? " · " + r.getInt("idle") + " idle" : "")
                    + " · Sample " + Reading.time(sample);
                if (Reading.freshQueue(now, checked, sample, r.optLong("queueSample", 0))) {
                    int queued = r.optInt("localQueued", -1);
                    if (queued >= 0 && queued <= 100000) body += "\nMac · " + queued + " queued";
                    for (String key : new String[]{"github", "blacksmith"}) {
                        JSONObject jobs = r.optJSONObject(key);
                        if (jobs == null || jobs.optInt("running",-1) < 0 || jobs.optInt("queued",-1) < 0) continue;
                        body += "\n" + (key.equals("github") ? "GitHub" : "Blacksmith")
                            + " · " + jobs.getInt("running") + " running · " + jobs.getInt("queued") + " queued";
                    }
                }
            }
            prefs.edit().putLong("last:" + host, checked).apply();
            return body + "\nAs of " + Reading.time(checked);
        } catch (Exception ignored) {
            return error + "\nLast response " + Reading.time(prefs.getLong("last:" + host,0));
        } finally {
            if (connection != null) connection.disconnect();
        }
    }

    static void update(Context c, String result) {
        RemoteViews views = new RemoteViews(c.getPackageName(), R.layout.widget);
        views.setTextViewText(R.id.report, result);
        views.setOnClickPendingIntent(R.id.card, PendingIntent.getActivity(c, 0,
            new Intent(c, Dashboard.class), PendingIntent.FLAG_IMMUTABLE));
        AppWidgetManager.getInstance(c).updateAppWidget(new ComponentName(c,StatusWidget.class), views);
    }

    @Override public void onUpdate(Context c, AppWidgetManager manager, int[] ids) {
        final PendingResult task = goAsync();
        new Thread(() -> {
            try {
                String host = prefs(c).getString("host","");
                String body = fetch(c,host,false);
                if (host.equals(prefs(c).getString("host",""))) update(c,body);
            } finally { task.finish(); }
        }).start();
    }
}
