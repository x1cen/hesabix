package ir.hesabix.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import ir.hesabix.app.R

private val HesabixFontFamily = FontFamily(
    Font(resId = R.font.gheychi_fa_regular, weight = FontWeight.Normal),
    Font(resId = R.font.gheychi_fa_regular, weight = FontWeight.Medium),
    Font(resId = R.font.gheychi_fa_semibold, weight = FontWeight.SemiBold),
    Font(resId = R.font.gheychi_fa_semibold, weight = FontWeight.Bold),
)

private val BaseTypography = Typography()

private val HesabixTypography = Typography(
    displayLarge = BaseTypography.displayLarge.copy(fontFamily = HesabixFontFamily, fontFeatureSettings = "tnum"),
    displayMedium = BaseTypography.displayMedium.copy(fontFamily = HesabixFontFamily, fontFeatureSettings = "tnum"),
    displaySmall = BaseTypography.displaySmall.copy(fontFamily = HesabixFontFamily, fontFeatureSettings = "tnum"),
    headlineLarge = BaseTypography.headlineLarge.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.Bold, fontFeatureSettings = "tnum"),
    headlineMedium = BaseTypography.headlineMedium.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.SemiBold, fontFeatureSettings = "tnum"),
    headlineSmall = BaseTypography.headlineSmall.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.SemiBold, fontFeatureSettings = "tnum"),
    titleLarge = BaseTypography.titleLarge.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.SemiBold, fontFeatureSettings = "tnum"),
    titleMedium = BaseTypography.titleMedium.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.SemiBold, fontFeatureSettings = "tnum"),
    titleSmall = BaseTypography.titleSmall.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum"),
    bodyLarge = BaseTypography.bodyLarge.copy(fontFamily = HesabixFontFamily, fontFeatureSettings = "tnum"),
    bodyMedium = BaseTypography.bodyMedium.copy(fontFamily = HesabixFontFamily, fontFeatureSettings = "tnum"),
    bodySmall = BaseTypography.bodySmall.copy(fontFamily = HesabixFontFamily, fontFeatureSettings = "tnum"),
    labelLarge = BaseTypography.labelLarge.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.SemiBold, fontFeatureSettings = "tnum"),
    labelMedium = BaseTypography.labelMedium.copy(fontFamily = HesabixFontFamily, fontWeight = FontWeight.Medium, fontFeatureSettings = "tnum"),
    labelSmall = BaseTypography.labelSmall.copy(fontFamily = HesabixFontFamily, fontFeatureSettings = "tnum"),
)

private val HesabixShapes = Shapes(
    small = RoundedCornerShape(10.dp),
    medium = RoundedCornerShape(16.dp),
    large = RoundedCornerShape(22.dp),
    extraLarge = RoundedCornerShape(28.dp),
)

@Immutable
data class HesabixSemanticColors(
    val isDark: Boolean,
    val positive: Color,
    val positiveContainer: Color,
    val negative: Color,
    val negativeContainer: Color,
    val warning: Color,
    val warningContainer: Color,
    val info: Color,
    val infoContainer: Color,
    val cardBorder: Color,
    val cardElevated: Color,
    val heroStart: Color,
    val heroMid: Color,
    val heroEnd: Color,
    val textMuted: Color,
)

private val DarkSemantic = HesabixSemanticColors(
    isDark = true,
    positive = Color(0xFF10B981),
    positiveContainer = Color(0xFF0E2F26),
    negative = Color(0xFFF43F5E),
    negativeContainer = Color(0xFF3A1522),
    warning = Color(0xFFF59E0B),
    warningContainer = Color(0xFF36250B),
    info = Color(0xFF38BDF8),
    infoContainer = Color(0xFF0D283D),
    cardBorder = Color(0xFF1E293B),
    cardElevated = Color(0xFF172235),
    heroStart = Color(0xFF0B1424),
    heroMid = Color(0xFF0E3342),
    heroEnd = Color(0xFF0F6B64),
    textMuted = Color(0xFF94A3B8),
)

private val LightSemantic = HesabixSemanticColors(
    isDark = false,
    positive = Color(0xFF059669),
    positiveContainer = Color(0xFFD1FAE5),
    negative = Color(0xFFE11D48),
    negativeContainer = Color(0xFFFFE4E6),
    warning = Color(0xFFD97706),
    warningContainer = Color(0xFFFEF3C7),
    info = Color(0xFF0284C7),
    infoContainer = Color(0xFFE0F2FE),
    cardBorder = Color(0xFFE2E8F0),
    cardElevated = Color(0xFFF1F5F9),
    heroStart = Color(0xFF0F172A),
    heroMid = Color(0xFF113F4C),
    heroEnd = Color(0xFF0F766E),
    textMuted = Color(0xFF64748B),
)

val LocalHesabixColors = staticCompositionLocalOf { DarkSemantic }

private val DarkPalette = darkColorScheme(
    primary = Color(0xFF14B8A6),
    onPrimary = Color(0xFF042F2E),
    primaryContainer = Color(0xFF0F3D39),
    onPrimaryContainer = Color(0xFF99F6E4),
    secondary = Color(0xFF38BDF8),
    onSecondary = Color(0xFF082F49),
    background = Color(0xFF0B1120),
    surface = Color(0xFF111827),
    surfaceVariant = Color(0xFF182234),
    onBackground = Color(0xFFF8FAFC),
    onSurface = Color(0xFFF8FAFC),
    onSurfaceVariant = Color(0xFFCBD5E1),
    outline = Color(0xFF283548),
    outlineVariant = Color(0xFF1E293B),
    error = Color(0xFFF43F5E),
    onError = Color(0xFFFFFFFF),
)

private val LightPalette = lightColorScheme(
    primary = Color(0xFF0F766E),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFCCFBF1),
    onPrimaryContainer = Color(0xFF134E4A),
    secondary = Color(0xFF0284C7),
    onSecondary = Color(0xFFFFFFFF),
    background = Color(0xFFF6F8FB),
    surface = Color(0xFFFFFFFF),
    surfaceVariant = Color(0xFFEEF2F7),
    onBackground = Color(0xFF0F172A),
    onSurface = Color(0xFF0F172A),
    onSurfaceVariant = Color(0xFF475569),
    outline = Color(0xFFCBD5E1),
    outlineVariant = Color(0xFFE2E8F0),
    error = Color(0xFFE11D48),
    onError = Color(0xFFFFFFFF),
)

@Composable
fun HesabixTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(
        LocalHesabixColors provides if (darkTheme) DarkSemantic else LightSemantic,
    ) {
        MaterialTheme(
            colorScheme = if (darkTheme) DarkPalette else LightPalette,
            typography = HesabixTypography,
            shapes = HesabixShapes,
            content = content,
        )
    }
}
