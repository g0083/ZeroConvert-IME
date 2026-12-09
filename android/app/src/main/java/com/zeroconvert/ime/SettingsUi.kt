package com.zeroconvert.ime

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.animateScrollBy
import kotlin.math.abs
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Speed
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material.icons.outlined.Translate
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextFieldColors
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

data class SettingsTab(
    val id: String,
    val label: String,
    val icon: ImageVector
)

val SettingsTabs = listOf(
    SettingsTab("input", "入力", Icons.Outlined.Keyboard),
    SettingsTab("appearance", "外観", Icons.Outlined.Palette),
    SettingsTab("conversion", "変換", Icons.Outlined.Tune),
    SettingsTab("data", "データ", Icons.Outlined.Storage),
    SettingsTab("translation", "翻訳", Icons.Outlined.Translate),
    SettingsTab("benchmark", "モデル", Icons.Outlined.Speed),
    SettingsTab("about", "情報", Icons.Outlined.Info)
)

@Composable
fun SettingsSection(
    title: String,
    palette: ZeroConPalette,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit
) {
    Column(
        modifier = modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Text(
            text = title,
            color = palette.textPrimary,
            fontSize = 14.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-0.1).sp
        )
        SettingsCard(palette = palette, content = content)
    }
}

@Composable
fun SettingsCard(
    palette: ZeroConPalette,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit
) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .background(palette.surface)
            .border(1.dp, palette.borderSubtle, RoundedCornerShape(10.dp)),
        content = content
    )
}

@Composable
fun SettingsInnerCard(
    palette: ZeroConPalette,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit
) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(palette.surfaceElevated),
        content = content
    )
}

@Composable
fun SettingsDivider(palette: ZeroConPalette) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(1.dp)
            .background(palette.borderSubtle)
    )
}

@Composable
fun SettingsRow(
    title: String,
    palette: ZeroConPalette,
    description: String? = null,
    badge: String? = null,
    control: @Composable () -> Unit
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .padding(end = 12.dp),
            verticalArrangement = Arrangement.spacedBy(3.dp)
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Text(
                    text = title,
                    color = palette.textPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    lineHeight = 20.sp
                )
                if (badge != null) {
                    SettingsBadge(badge, palette)
                }
            }
            if (!description.isNullOrBlank()) {
                Text(
                    text = description,
                    color = palette.textMuted,
                    fontSize = 12.sp,
                    lineHeight = 17.sp
                )
            }
        }
        control()
    }
}

@Composable
fun SettingsSwitchRow(
    title: String,
    checked: Boolean,
    palette: ZeroConPalette,
    onCheckedChange: (Boolean) -> Unit,
    description: String? = null,
    badge: String? = null,
    enabled: Boolean = true
) {
    SettingsRow(
        title = title,
        palette = palette,
        description = description,
        badge = badge
    ) {
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            enabled = enabled,
            colors = SwitchDefaults.colors(
                checkedThumbColor = palette.onAccent,
                checkedTrackColor = palette.primaryAccent,
                uncheckedThumbColor = palette.textSecondary,
                uncheckedTrackColor = palette.surfaceElevated,
                uncheckedBorderColor = palette.borderSubtle
            )
        )
    }
}

@Composable
fun SettingsNote(
    text: String,
    palette: ZeroConPalette,
    modifier: Modifier = Modifier
) {
    Text(
        text = text,
        color = palette.textMuted,
        fontSize = 12.sp,
        lineHeight = 17.sp,
        modifier = modifier.padding(horizontal = 16.dp, vertical = 12.dp)
    )
}

@Composable
fun SettingsBadge(text: String, palette: ZeroConPalette) {
    Surface(
        shape = RoundedCornerShape(4.dp),
        color = palette.primaryAccent.copy(alpha = 0.14f)
    ) {
        Text(
            text = text,
            color = palette.primaryAccent,
            fontSize = 10.sp,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(horizontal = 5.dp, vertical = 2.dp)
        )
    }
}

@Composable
fun SettingsLoadingBar(
    loading: Boolean,
    status: String,
    palette: ZeroConPalette,
    modifier: Modifier = Modifier
) {
    // モデルの状態は、細い進行バーと1行の文字で示す。ロード完了後も文字は残す。
    val isError = status.startsWith("エラー")
    val dotColor = when {
        isError -> palette.danger
        loading -> palette.warningAmber
        else -> palette.readyEmerald
    }
    Column(modifier = modifier.fillMaxWidth()) {
        // 高さは固定し、状態が変わっても下の本文が跳ねないようにする。
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(3.dp)
                .clipToBounds()
        ) {
            if (loading) {
                val transition = rememberInfiniteTransition(label = "settingsLoadingBar")
                val phase by transition.animateFloat(
                    initialValue = 0f,
                    targetValue = 1f,
                    animationSpec = infiniteRepeatable(
                        animation = tween(durationMillis = 1200, easing = LinearEasing),
                        repeatMode = RepeatMode.Restart
                    ),
                    label = "settingsLoadingPhase"
                )
                Canvas(modifier = Modifier.fillMaxSize()) {
                    drawRect(color = palette.surfaceElevated, size = size)
                    val segmentWidth = size.width * 0.4f
                    val left = (size.width + segmentWidth) * phase - segmentWidth
                    drawRect(
                        color = palette.primaryAccent,
                        topLeft = Offset(left, 0f),
                        size = Size(segmentWidth, size.height)
                    )
                }
            }
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 20.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Box(
                modifier = Modifier
                    .size(6.dp)
                    .background(dotColor, CircleShape)
            )
            Text(
                text = status,
                color = if (isError) palette.danger else palette.textMuted,
                fontSize = 11.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
fun <T> SettingsSegmented(
    options: List<Pair<T, String>>,
    selected: T,
    palette: ZeroConPalette,
    onSelected: (T) -> Unit,
    modifier: Modifier = Modifier
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(palette.surfaceElevated, RoundedCornerShape(8.dp))
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp)
    ) {
        options.forEach { (value, label) ->
            val isSelected = value == selected
            Surface(
                modifier = Modifier
                    .weight(1f)
                    .clickable { onSelected(value) },
                shape = RoundedCornerShape(6.dp),
                color = if (isSelected) palette.surface else Color.Transparent,
                border = if (isSelected) BorderStroke(1.dp, palette.borderSubtle) else null
            ) {
                Box(
                    modifier = Modifier.padding(vertical = 8.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text(
                        text = label,
                        color = if (isSelected) palette.textPrimary else palette.textSecondary,
                        fontSize = 11.sp,
                        lineHeight = 15.sp,
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Medium,
                        textAlign = TextAlign.Center,
                        maxLines = 2,
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 2.dp)
                    )
                }
            }
        }
    }
}

/**
 * Theme picker: a "system" toggle plus one swatch per palette. Each swatch
 * previews its own colors so the choice is visible before it is applied.
 */
@Composable
fun SettingsThemePicker(
    selected: String,
    palette: ZeroConPalette,
    onSelected: (String) -> Unit,
    modifier: Modifier = Modifier
) {
    val systemDark = isSystemInDarkTheme()
    val followsSystem = selected == ZERO_CON_THEME_SYSTEM
    Column(
        modifier = modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        SettingsSwitchRow(
            title = "システム連動",
            description = if (followsSystem) {
                "端末のダークモードに合わせて、グラファイトまたはペーパーを使います。"
            } else {
                "オフのときは下で選んだテーマを、端末設定に関係なく使います。"
            },
            checked = followsSystem,
            palette = palette,
            onCheckedChange = { enabled ->
                onSelected(
                    if (enabled) ZERO_CON_THEME_SYSTEM
                    else resolveZeroConThemeId(ZERO_CON_THEME_SYSTEM, systemDark)
                )
            }
        )
        ZeroConThemes.chunked(3).forEach { row ->
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                row.forEach { theme ->
                    ThemeSwatch(
                        theme = theme,
                        selected = theme.id == selected,
                        // In system mode no swatch is chosen, so mark the one the device resolves to.
                        implied = followsSystem &&
                            theme.id == resolveZeroConThemeId(selected, systemDark),
                        palette = palette,
                        onClick = { onSelected(theme.id) },
                        modifier = Modifier.weight(1f)
                    )
                }
                repeat(3 - row.size) { Spacer(modifier = Modifier.weight(1f)) }
            }
        }
    }
}

@Composable
private fun ThemeSwatch(
    theme: ZeroConTheme,
    selected: Boolean,
    implied: Boolean,
    palette: ZeroConPalette,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val swatch = theme.palette
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(swatch.canvas)
            .border(
                width = if (selected) 2.dp else 1.dp,
                color = when {
                    selected -> palette.primaryAccent
                    implied -> palette.primaryAccent.copy(alpha = 0.55f)
                    else -> palette.borderSubtle
                },
                shape = RoundedCornerShape(8.dp)
            )
            .clickable(onClick = onClick)
            .padding(8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Box(
                modifier = Modifier
                    .size(14.dp)
                    .background(swatch.primaryAccent, RoundedCornerShape(4.dp))
            )
            Box(
                modifier = Modifier
                    .size(14.dp)
                    .background(swatch.surfaceElevated, RoundedCornerShape(4.dp))
            )
            Box(
                modifier = Modifier
                    .size(14.dp)
                    .background(swatch.keyNormal, RoundedCornerShape(4.dp))
            )
        }
        Text(
            text = theme.label,
            color = swatch.textPrimary,
            fontSize = 11.sp,
            lineHeight = 15.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Text(
            text = if (theme.isDark) "暗色" else "明色",
            color = swatch.textMuted,
            fontSize = 10.sp,
            lineHeight = 13.sp,
            maxLines = 1
        )
    }
}

@Composable
fun SettingsCategoryHeader(
    tab: SettingsTab,
    expanded: Boolean,
    onToggle: () -> Unit,
    palette: ZeroConPalette,
    modifier: Modifier = Modifier
) {
    // 各区分は閉じた状態で並べ、タップで開閉する。
    Row(
        modifier = modifier
            .fillMaxWidth()
            .height(44.dp)
            .semantics { stateDescription = if (expanded) "開いている" else "閉じている" }
            .clickable(
                role = Role.Button,
                onClickLabel = if (expanded) "閉じる" else "開く",
                onClick = onToggle
            ),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        Box(
            modifier = Modifier
                .size(28.dp)
                .background(palette.primaryAccent, RoundedCornerShape(8.dp)),
            contentAlignment = Alignment.Center
        ) {
            Icon(
                imageVector = tab.icon,
                contentDescription = null,
                tint = palette.onAccent,
                modifier = Modifier.size(16.dp)
            )
        }
        Text(
            text = tab.label,
            color = palette.textPrimary,
            fontSize = 15.sp,
            fontWeight = FontWeight.SemiBold,
            letterSpacing = (-0.2).sp,
            modifier = Modifier.weight(1f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Icon(
            imageVector = if (expanded) Icons.Filled.ExpandLess else Icons.Filled.ExpandMore,
            contentDescription = null,
            tint = if (expanded) palette.primaryAccentSoft else palette.textSecondary,
            modifier = Modifier.size(20.dp)
        )
    }
}

/**
 * タブ切り替え時の横スライド遷移時間（ms）。
 * 隣接ページはきびきび動き、離れたページでも間延びしないよう上限を設ける。
 */
internal fun settingsTabTransitionDurationMillis(fromPage: Int, toPage: Int): Int {
    val distance = abs(toPage - fromPage)
    if (distance == 0) return 0
    return (260 + (distance - 1) * 35).coerceAtMost(380)
}

/**
 * 選択タブがタブバーの可視範囲に収まっていない場合だけ、最小限のスクロール量（px）を返す。
 * すでに完全に見えている場合は 0 を返し、手動スクロール位置を勝手に動かさない。
 */
internal fun computeTabRevealScrollDelta(
    itemOffset: Int,
    itemSize: Int,
    viewportStart: Int,
    viewportEnd: Int
): Int {
    if (itemOffset < viewportStart) return itemOffset - viewportStart
    val itemEnd = itemOffset + itemSize
    if (itemEnd > viewportEnd) return itemEnd - viewportEnd
    return 0
}

@Composable
fun SettingsTabBar(
    tabs: List<SettingsTab>,
    currentIndex: Int,
    palette: ZeroConPalette,
    onSelected: (index: Int) -> Unit,
    modifier: Modifier = Modifier,
    badgedTabIds: Set<String> = emptySet()
) {
    // 上部の横スライドタブ。すでに見えているタブでは手動スクロール位置を維持し、
    // スワイプ等で画面外のタブへ移ったときだけ最小限スクロールして表示する。
    val listState = rememberLazyListState()
    LaunchedEffect(currentIndex) {
        if (currentIndex !in tabs.indices) return@LaunchedEffect
        val layoutInfo = listState.layoutInfo
        val visibleItem = layoutInfo.visibleItemsInfo.firstOrNull { it.index == currentIndex }
        if (visibleItem != null) {
            val delta = computeTabRevealScrollDelta(
                itemOffset = visibleItem.offset,
                itemSize = visibleItem.size,
                viewportStart = layoutInfo.viewportStartOffset,
                viewportEnd = layoutInfo.viewportEndOffset
            )
            if (delta != 0) {
                listState.animateScrollBy(delta.toFloat())
            }
        } else {
            listState.animateScrollToItem(currentIndex)
        }
    }
    LazyRow(
        state = listState,
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp, vertical = 2.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        items(tabs, key = { it.id }) { tab ->
            val index = tabs.indexOf(tab)
            val selected = index == currentIndex
            val containerColor by animateColorAsState(
                targetValue = if (selected) palette.primaryAccent else palette.surface,
                animationSpec = tween(durationMillis = 200),
                label = "settingsTabContainer"
            )
            val borderColor by animateColorAsState(
                targetValue = if (selected) palette.primaryAccent else palette.borderSubtle,
                animationSpec = tween(durationMillis = 200),
                label = "settingsTabBorder"
            )
            val contentColor by animateColorAsState(
                targetValue = if (selected) palette.onAccent else palette.textSecondary,
                animationSpec = tween(durationMillis = 200),
                label = "settingsTabContent"
            )
            Surface(
                modifier = Modifier.selectable(selected = selected, role = Role.Tab) { onSelected(index) },
                shape = RoundedCornerShape(8.dp),
                color = containerColor,
                border = BorderStroke(1.dp, borderColor)
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp)
                ) {
                    Icon(
                        imageVector = tab.icon,
                        contentDescription = null,
                        tint = contentColor,
                        modifier = Modifier.size(16.dp)
                    )
                    Text(
                        text = tab.label,
                        color = contentColor,
                        fontSize = 13.sp,
                        fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                        maxLines = 1
                    )
                    if (tab.id in badgedTabIds) {
                        Box(
                            modifier = Modifier
                                .size(7.dp)
                                .background(
                                    color = if (selected) palette.onAccent else Color(0xFFDC2626),
                                    shape = androidx.compose.foundation.shape.CircleShape
                                )
                        )
                    }
                }
            }
        }
    }
}

@Composable
fun SettingsPrimaryButton(
    text: String,
    palette: ZeroConPalette,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true
) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier,
        shape = RoundedCornerShape(8.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = palette.primaryAccent,
            contentColor = palette.onAccent,
            disabledContainerColor = palette.surfaceElevated,
            disabledContentColor = palette.textMuted
        )
    ) {
        Text(
            text = text,
            fontSize = 13.sp,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1
        )
    }
}

@Composable
fun SettingsSecondaryButton(
    text: String,
    palette: ZeroConPalette,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true
) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier,
        shape = RoundedCornerShape(8.dp),
        border = BorderStroke(1.dp, palette.borderSubtle),
        colors = ButtonDefaults.buttonColors(
            containerColor = palette.surfaceElevated,
            contentColor = palette.textPrimary,
            disabledContainerColor = palette.surface,
            disabledContentColor = palette.textMuted
        )
    ) {
        Text(
            text = text,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1
        )
    }
}

@Composable
fun settingsTextFieldColors(palette: ZeroConPalette): TextFieldColors =
    OutlinedTextFieldDefaults.colors(
        focusedTextColor = palette.textPrimary,
        unfocusedTextColor = palette.textPrimary,
        disabledTextColor = palette.textMuted,
        focusedBorderColor = palette.primaryAccent,
        unfocusedBorderColor = palette.borderSubtle,
        disabledBorderColor = palette.borderSubtle,
        cursorColor = palette.primaryAccent,
        focusedContainerColor = Color.Transparent,
        unfocusedContainerColor = Color.Transparent,
        disabledContainerColor = Color.Transparent,
        focusedPlaceholderColor = palette.textMuted,
        unfocusedPlaceholderColor = palette.textMuted
    )
