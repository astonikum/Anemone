package app.anemone;

import android.app.NativeActivity;
import android.content.Intent;
import android.net.VpnService;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;

public class Main extends NativeActivity {
    static volatile CompletableFuture<Integer> pending;

    public String libraryPath() { return getApplicationInfo().nativeLibraryDir; }

    private int mtu = 1500;

    public int openVpn(int mtu) {
        this.mtu = mtu;
        CompletableFuture<Integer> result = new CompletableFuture<>();
        pending = result;
        try {
            runOnUiThread(() -> {
                Intent permission = VpnService.prepare(this);
                if (permission == null) launch();
                else startActivityForResult(permission, 101);
            });
            return result.get(90, TimeUnit.SECONDS);
        } catch (Exception e) {
            stopVpn();
            return -1;
        } finally { pending = null; }
    }

    private void launch() {
        if (pending != null) startForegroundService(new Intent(this, Tunnel.class).putExtra("mtu",mtu));
    }

    @Override protected void onActivityResult(int code, int status, Intent data) {
        if (code != 101) { super.onActivityResult(code,status,data); return; }
        if (status == RESULT_OK) launch();
        else if (pending != null) pending.complete(-1);
    }

    public void stopVpn() { stopService(new Intent(this, Tunnel.class)); }
}
