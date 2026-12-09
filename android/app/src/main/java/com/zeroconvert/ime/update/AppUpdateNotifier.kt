package com.zeroconvert.ime.update

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.zeroconvert.ime.MainActivity
import com.zeroconvert.ime.R

object AppUpdateNotifier {
    const val CHANNEL_ID = "zerocon_app_updates"
    const val EXTRA_OPEN_TAB = "com.zeroconvert.ime.EXTRA_OPEN_TAB"
    const val TAB_ABOUT = "about"

    private const val NOTIFICATION_ID = 41001
    private const val PREFS_NAME = "zerocon_update_prefs"
    private const val KEY_LAST_NOTIFIED_VERSION = "last_notified_version"

    fun hasNotificationPermission(context: Context): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS
            ) == PackageManager.PERMISSION_GRANTED
        } else {
            true
        }
    }

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
            ?: return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "アプリの更新",
            NotificationManager.IMPORTANCE_DEFAULT
        ).apply {
            description = "ZeroCon Keyboard の新しいバージョンを通知します"
        }
        manager.createNotificationChannel(channel)
    }

    fun notifyIfNewVersion(
        context: Context,
        latestVersion: String,
        releaseName: String? = null
    ): Boolean {
        if (latestVersion.isBlank()) return false
        if (!hasNotificationPermission(context)) return false

        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        if (prefs.getString(KEY_LAST_NOTIFIED_VERSION, null) == latestVersion) {
            return false
        }

        ensureChannel(context)

        val openAboutIntent = Intent(context, MainActivity::class.java).apply {
            putExtra(EXTRA_OPEN_TAB, TAB_ABOUT)
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        val pendingIntent = PendingIntent.getActivity(
            context,
            NOTIFICATION_ID,
            openAboutIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val title = "ZeroCon Keyboard の更新があります"
        val body = if (!releaseName.isNullOrBlank() && !releaseName.contains(latestVersion)) {
            "新しいバージョン v$latestVersion（$releaseName）を利用できます。"
        } else {
            "新しいバージョン v$latestVersion を利用できます。タップして更新画面を開きます。"
        }

        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setAutoCancel(true)
            .setContentIntent(pendingIntent)
            .build()

        return runCatching {
            NotificationManagerCompat.from(context).notify(NOTIFICATION_ID, notification)
            prefs.edit().putString(KEY_LAST_NOTIFIED_VERSION, latestVersion).apply()
            true
        }.getOrDefault(false)
    }
}
