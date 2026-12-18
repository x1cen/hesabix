package ir.hesabix.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import ir.hesabix.app.R

private val HesabixFontFamily = FontFamily(
    Font(resId = R.font.gheychi_fa_regular, weight = FontWeight.Normal),
    Font(resId = R.font.gheychi_fa_regular, weight = FontWeight.Medium),
    Font(resId = R.font.gheychi_fa_semibold, weight = FontWeight.SemiBold),
    Font(resId = R.font.gheychi_fa_semibold, weight = FontWeight.Bold),
)

private val BaseTypography = Typography()

private val HesabixTypography = Typography(
    displayLarge = BaseTypography.displayLarge.copy(fontFamily = HesabixFontFamily),
    displayMedium = BaseTypography.displayMedium.copy(fontFamily = HesabixFontFamily),
    displaySmall = BaseTypography.displaySmall.copy(fontFamily = HesabixFontFamily),
    headlineLarge = BaseTypography.headlineLarge.copy(fontFamily = HesabixFontFamily),
    headlineMedium = BaseTypography.headlineMedium.copy(fontFamily = HesabixFontFamily),
    headlineSmall = BaseTypography.headlineSmall.copy(fontFamily = HesabixFontFamily),
    titleLarge = BaseTypography.titleLarge.copy(fontFamily = HesabixFontFamily),
    titleMedium = BaseTypography.titleMedium.copy(fontFamily = HesabixFontFamily),
    titleSmall = BaseTypography.titleSmall.copy(fontFamily = HesabixFontFamily),
    bodyLarge = BaseTypography.bodyLarge.copy(fontFamily = HesabixFontFamily),
    bodyMedium = BaseTypography.bodyMedium.copy(fontFamily = HesabixFontFamily),
    bodySmall = BaseTypography.bodySmall.copy(fontFamily = HesabixFontFamily),
    labelLarge = BaseTypography.labelLarge.copy(fontFamily = HesabixFontFamily),
    labelMedium = BaseTypography.labelMedium.copy(fontFamily = HesabixFontFamily),
    labelSmall = BaseTypography.labelSmall.copy(fontFamily = HesabixFontFamily),
)

private val DarkPalette = darkColorScheme(
    primary = Color(0xFF14B8A6),
    onPrimary = Color(0xFF042F2E),
    background = Color(0xFF0F172A),
    surface = Color(0xFF1E293B),
    onBackground = Color(0xFFF8FAFC),
    onSurface = Color(0xFFF8FAFC),
    outline = Color(0xFF334155),
    error = Color(0xFFEF4444),
)

private val LightPalette = lightColorScheme(
    primary = Color(0xFF0F766E),
    onPrimary = Color(0xFFFFFFFF),
    background = Color(0xFFF6F7F9),
    surface = Color(0xFFFFFFFF),
    onBackground = Color(0xFF111827),
    onSurface = Color(0xFF111827),
    outline = Color(0xFFE5E7EB),
    error = Color(0xFFB91C1C),
)

@Composable
fun HesabixTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    MaterialTheme(
        colorScheme = if (darkTheme) DarkPalette else LightPalette,
        typography = HesabixTypography,
        content = content,
    )
}
