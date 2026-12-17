package app.anemone;

import android.app.*;
import android.content.Intent;
import android.net.VpnService;
import android.os.ParcelFileDescriptor;
import android.os.Build;

public class Tunnel extends VpnService {
    @Override public int onStartCommand(Intent intent, int flags, int id) {
        var request = Main.pending;
        if (request == null) { stopSelf(); return START_NOT_STICKY; }
        try {
            getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel("vpn", "VPN", NotificationManager.IMPORTANCE_LOW));
            startForeground(1,new Notification.Builder(this,"vpn")
                .setContentTitle("Anemone VPN").setSmallIcon(android.R.drawable.ic_lock_lock)
                .setOngoing(true).build());
            Builder builder = new Builder().setSession("Anemone")
                    .setMtu(intent.getIntExtra("mtu",1500)).addAddress("10.77.0.2",32).addAddress("fd77::2",128)
                    .addRoute("0.0.0.0",0).addRoute("::",0).addDnsServer("1.1.1.1").addDnsServer("1.0.0.1")
                    .addDisallowedApplication(getPackageName()).setBlocking(false);
            if (Build.VERSION.SDK_INT >= 29) builder.setMetered(false);
            try (ParcelFileDescriptor tun = builder.establish()) {
                if (tun == null || request != Main.pending) throw new IllegalStateException();
                request.complete(tun.detachFd());
            }
        } catch (Exception e) { request.complete(-1); stopSelf(); }
        return START_NOT_STICKY;
    }
}
