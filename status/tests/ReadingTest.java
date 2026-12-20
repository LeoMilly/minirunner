package app.minirunner.status;

public class ReadingTest {
    public static void main(String[] args) {
        assert Reading.validHost("mini.example.ts.net");
        for (String host: new String[] {"localhost", "user@x.y.ts.net", "x.y.ts.net/stop", "x.y.ts.net.example", "https://x.y.ts.net"})
            assert !Reading.validHost(host);
        assert Reading.runner(1000, 950, "paused", 2, 0).contains("2 busy");
        assert Reading.runner(1100, 950, "monitoring", 2, 0).contains("stale");
        assert Reading.runner(1000, 0, "unknown", -1, -1).contains("unknown");
        assert Reading.freshQueue(1000, 990, 975, 940);
        assert !Reading.freshQueue(1001, 990, 975, 940);
        assert !Reading.freshQueue(1000, 990, 975, 976);
        assert !Reading.freshQueue(1000, 990, 975, 0);
        System.out.println("Android hostname and freshness tests passed");
    }
}
