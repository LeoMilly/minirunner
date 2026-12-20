package app.minirunner.status;

import android.app.Activity;
import android.os.Bundle;
import android.widget.*;
import java.util.Locale;

public class Dashboard extends Activity {
    @Override public void onCreate(Bundle b) {
        super.onCreate(b);
        ScrollView scroll = new ScrollView(this);
        LinearLayout stack = new LinearLayout(this);
        stack.setOrientation(LinearLayout.VERTICAL);
        int pad = (int)(24 * getResources().getDisplayMetrics().density);
        stack.setPadding(pad, pad*2, pad, pad);
        scroll.addView(stack);
        scroll.setOnApplyWindowInsetsListener((v,i) -> {
            v.setPadding(0,i.getSystemWindowInsetTop(),0,i.getSystemWindowInsetBottom());
            return i;
        });
        TextView title = new TextView(this);
        title.setText("Mac mini  /  MiniRunner");
        title.setTextSize(23);
        stack.addView(title);
        EditText host = new EditText(this);
        host.setHint("mac.tailnet.ts.net");
        host.setSingleLine();
        host.setInputType(android.text.InputType.TYPE_CLASS_TEXT | android.text.InputType.TYPE_TEXT_VARIATION_URI);
        host.setText(StatusWidget.prefs(this).getString("host",""));
        stack.addView(host);
        Button refresh = new Button(this);
        refresh.setText("Check and update widget");
        stack.addView(refresh);
        TextView body = new TextView(this);
        body.setTextSize(17);
        body.setLineSpacing(10,1.1f);
        body.setPadding(0,pad,0,pad);
        body.setText("Unknown · enter your private Mac hostname to check.");
        stack.addView(body);
        TextView note = new TextView(this);
        note.setText("Last report only. Widget updates are scheduled by Android. Tap the widget to open this screen.");
        stack.addView(note);
        setContentView(scroll);
        refresh.setOnClickListener(v -> {
            String name = host.getText().toString().trim().toLowerCase(Locale.ROOT);
            if (!Reading.validHost(name)) { host.setError("Use a full .ts.net hostname without https://"); return; }
            StatusWidget.prefs(this).edit().putString("host", name).apply();
            refresh.setEnabled(false);
            host.setEnabled(false);
            body.setText("Checking…");
            new Thread(() -> {
                String result = StatusWidget.fetch(this,name,true);
                if (name.equals(StatusWidget.prefs(this).getString("host",""))) {
                    StatusWidget.update(this,result.replaceFirst("(?s)\\nCPU .*?\\nAs of ", "\nAs of "));
                }
                runOnUiThread(() -> { body.setText(result); refresh.setEnabled(true); host.setEnabled(true); });
            }).start();
        });
    }
}
