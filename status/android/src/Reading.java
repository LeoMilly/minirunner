package app.minirunner.status;

import java.time.Instant;
import java.time.ZoneId;
import java.time.format.DateTimeFormatter;
import java.util.Locale;

final class Reading {
    static boolean validHost(String host) {
        return host.matches("[a-z0-9][a-z0-9-]{0,62}\\.[a-z0-9][a-z0-9-]{0,62}\\.ts\\.net");
    }

    static String time(long at) {
        return at <= 0 ? "Never" : DateTimeFormatter.ofPattern("MMM d, HH:mm", Locale.getDefault())
            .withZone(ZoneId.systemDefault()).format(Instant.ofEpochSecond(at));
    }

    static boolean freshQueue(long now, long checked, long sample, long queueSample) {
        return queueSample > 0 && queueSample <= sample && sample <= checked
            && queueSample <= now && now - queueSample <= 60;
    }

    static String runner(long now, long at, String state, int busy, int free) {
        if (at <= 0 || at > now + 60) return "Runner unknown";
        if (now - at > 120 || state.equals("stale")) return "Runner stale · " + time(at);
        if (busy < 0 || free < 0) return "Runner unknown";
        return state + " · " + busy + " busy · " + free + " free";
    }
}
