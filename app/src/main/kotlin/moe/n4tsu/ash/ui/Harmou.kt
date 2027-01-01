package moe.n4tsu.ash.ui

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import droidmony.Firmware
import droidmony.Meter
import java.text.NumberFormat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import moe.n4tsu.ash.Firm
import moe.n4tsu.ash.FirmwareStore
import moe.n4tsu.ash.Home
import moe.n4tsu.ash.Installer
import moe.n4tsu.ash.Job
import moe.n4tsu.ash.Limits
import moe.n4tsu.ash.R
import moe.n4tsu.ash.text

private val phoneFirmware by lazy {
    Firmware.offers.first { it.id == "pura70-7.0.0.130" }
}

@Composable
internal fun HarmouDeviceChecks() {
    val live = LocalLive.current
    val context = LocalContext.current
    val memory = remember(context) { Limits.memoryGb(context) }
    val free = live.free
    Question(R.drawable.ic_phone_android, t(R.string.harmou_check), t(R.string.harmou_requirement)) {
        Surface(
            Modifier.fillMaxWidth().animateContentSize(),
            shape = RoundedCornerShape(24.dp),
            color = MaterialTheme.colorScheme.surfaceBright
        ) {
            Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    if (live.known) decimalGb(free) else "…",
                    style = MaterialTheme.typography.displaySmall,
                    color = MaterialTheme.colorScheme.primary
                )
                Text(t(R.string.harmou_available), style = MaterialTheme.typography.bodyMedium)
                if (live.known && free < Limits.HARMOU_FREE_BYTES) {
                    Text(t(R.string.harmou_need_more, decimalGb(Limits.HARMOU_FREE_BYTES - free)))
                }
            }
        }
        Group {
            line(R.drawable.ic_memory, t(R.string.chip), Limits.chip.ifBlank { "—" }) {
                CompatibilityIcon(Limits.snapdragon && Limits.arm64)
            }
            line(R.drawable.ic_settings, "Android", "${Build.VERSION.RELEASE} · 12+") {
                CompatibilityIcon(Build.VERSION.SDK_INT >= 31)
            }
            line(R.drawable.ic_terminal, "Kernel", "${Limits.kernel.substringBefore('-')} · 4.19+") {
                CompatibilityIcon(Limits.kernelGood)
            }
            line(R.drawable.ic_memory, t(R.string.memory), if (memory > 0) "$memory GB · 6 GB+" else "—") {
                CompatibilityIcon(memory == 0 || memory >= Meter.MIN_RAM_GB)
            }
        }
        if (!Limits.snapdragonReady) Notice(R.drawable.ic_warning, t(R.string.harmou_unsupported), true)
        if (memory in 1 until Meter.MIN_RAM_GB) Notice(R.drawable.ic_warning, t(R.string.memory_too_low), true)
    }
}

@Composable
private fun CompatibilityIcon(pass: Boolean) {
    Sign(
        if (pass) R.drawable.ic_check_circle else R.drawable.ic_warning,
        t(if (pass) R.string.harmou_pass else R.string.harmou_attention)
    )
}

@Composable
internal fun RowScope.HarmouCheckAction(height: Dp, next: () -> Unit) {
    val live = LocalLive.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val room = live.known && live.free >= Limits.HARMOU_FREE_BYTES
    val compatible = Limits.snapdragonReady && Limits.memorySupported(context)
    if (live.known && !room) {
        Onward(t(R.string.harmou_storage), height) {
            runCatching { context.startActivity(Intent(Settings.ACTION_INTERNAL_STORAGE_SETTINGS)) }
                .recoverCatching { context.startActivity(Intent(Settings.ACTION_SETTINGS)) }
        }
        TextButton(onClick = { scope.launch { live.look() } }) { Text(t(R.string.harmou_recheck)) }
    } else {
        Onward(t(R.string.next), height, enabled = room && compatible, onClick = next)
    }
}

@Composable
internal fun HarmouHome(open: (String) -> Unit) {
    val live = LocalLive.current
    val context = LocalContext.current
    val device = live.device(live.last) ?: live.devices.firstOrNull()
    val job = Installer.jobs.firstOrNull { it.big && !it.apps && (it.running || it.error != null) }
    val power = rememberPower()
    Page("Harmou", back = null, large = true) { padding ->
        HarmouColumn(padding) {
            val stage = device?.let { live.stage(it.id) }
            Surface(
                Modifier.fillMaxWidth().animateContentSize(),
                shape = RoundedCornerShape(24.dp),
                color = MaterialTheme.colorScheme.surfaceBright
            ) {
                Column(Modifier.padding(22.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                        Logo(48.dp)
                        Column(Modifier.weight(1f)) {
                            Text("HarmonyOS 7", style = MaterialTheme.typography.headlineSmall)
                            Text(phoneFirmware.name, style = MaterialTheme.typography.bodyMedium)
                        }
                    }
                    when {
                        !live.known -> LinearProgressIndicator(Modifier.fillMaxWidth())
                        job != null -> JobCard(job, open = { open("job/${job.number}") })
                        device != null && stage != null -> {
                            if (stage.busy) StageBar(stage, live.states[device.id])
                            Text(if (stage == droidmony.Stage.OFF) t(R.string.harmou_ready) else t(stage.text))
                            Button(
                                onClick = { if (live.on(device.id)) live.show(device.id) else power.start(device.id) },
                                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                                enabled = Limits.snapdragonReady && stage != droidmony.Stage.STOPPING
                            ) { Text(t(if (live.on(device.id)) R.string.harmou_open else R.string.harmou_start)) }
                            TextButton(onClick = { open("device/${device.id}") }) { Text(device.name) }
                        }
                        else -> Button(
                            onClick = { open("new") },
                            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                            enabled = Limits.snapdragonReady
                        ) { Text(t(R.string.harmou_prepare)) }
                    }
                }
            }
            if (!Limits.snapdragonReady) Notice(R.drawable.ic_warning, t(R.string.harmou_unsupported), true)
            if (Build.VERSION.SDK_INT >= 33) {
                TextButton(onClick = {
                    runCatching { context.startActivity(Intent(Settings.ACTION_APP_LOCALE_SETTINGS, Uri.parse("package:" + context.packageName))) }
                        .recoverCatching { context.startActivity(Intent(Settings.ACTION_SETTINGS)) }
                }) { Text(t(R.string.harmou_language)) }
            }
        }
    }
}

@Composable
internal fun HarmouFirmwarePage(back: () -> Unit, made: (Job) -> Unit) {
    val live = LocalLive.current
    val context = LocalContext.current
    val host = androidx.activity.compose.LocalActivity.current as? Home
    val scope = rememberCoroutineScope()
    var checking by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var mobile by remember { mutableStateOf(false) }
    val offer = phoneFirmware
    val allowed = live.known && live.free >= Limits.HARMOU_FREE_BYTES &&
        Limits.snapdragonReady && Limits.memorySupported(context) && !checking
    fun install(firm: Firm) {
        if (Installer.free(context) < Limits.HARMOU_FREE_BYTES) {
            error = live.t(R.string.harmou_requirement)
            return
        }
        host?.ask(Manifest.permission.POST_NOTIFICATIONS)
        // Keep the partial package so a broken connection can resume.
        made(Installer.install(context, firm, offer.name, "phone", live.say, keepZip = firm.url != null))
    }
    val download = { install(Firm(offer.name, url = offer.url)) }
    val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            checking = true
            error = null
            scope.launch {
                try {
                    val firm = withContext(Dispatchers.IO) {
                        FirmwareStore.rememberDoc(context, uri)
                        val picked = Firm(Installer.name(context, uri), uri = uri)
                        val pack = picked.source(context, { false }) {}.use { Firmware.look(it) }
                        if (pack.exactOffer?.id != offer.id) throw IllegalArgumentException(live.t(R.string.harmou_wrong_zip))
                        Firm(picked.name, uri = uri, pack = pack)
                    }
                    install(firm)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    error = e.message ?: live.t(R.string.harmou_wrong_zip)
                } finally {
                    checking = false
                }
            }
        }
    }
    if (mobile) Sure(t(R.string.download_over_mobile_data), t(R.string.about_will_be_used_wi, decimalGb(offer.size)),
        t(R.string.download), close = { mobile = false }) { mobile = false; download() }
    Page(t(R.string.harmou_prepare), back, large = true) { padding ->
        HarmouColumn(padding) {
            Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(24.dp), color = MaterialTheme.colorScheme.surfaceBright) {
                Column(Modifier.padding(22.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(offer.name, style = MaterialTheme.typography.headlineSmall)
                    Text("HarmonyOS ${offer.version}", style = MaterialTheme.typography.bodyLarge)
                    Text(t(R.string.harmou_requirement), style = MaterialTheme.typography.bodyMedium)
                }
            }
            if (checking) LinearProgressIndicator(Modifier.fillMaxWidth())
            error?.let { Notice(R.drawable.ic_warning, it, true) }
            Button(
                onClick = {
                    val net = context.getSystemService(android.net.ConnectivityManager::class.java)
                    if (net?.isActiveNetworkMetered == true) mobile = true else download()
                },
                enabled = allowed,
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
            ) { Text(t(R.string.harmou_download, decimalGb(offer.size))) }
            OutlinedButton(
                onClick = { choose.launch(arrayOf("application/zip", "application/octet-stream")) },
                enabled = allowed,
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
            ) { Text(t(R.string.harmou_import)) }
        }
    }
}

@Composable
private fun HarmouColumn(padding: PaddingValues, content: @Composable ColumnScope.() -> Unit) {
    Box(Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()), Alignment.TopCenter) {
        Column(
            Modifier.widthIn(max = 560.dp).fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 12.dp, bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
            content = content
        )
    }
}

private fun decimalGb(bytes: Long): String {
    val format = NumberFormat.getNumberInstance().apply { maximumFractionDigits = 2 }
    return "${format.format(bytes / 1_000_000_000.0)} GB"
}
