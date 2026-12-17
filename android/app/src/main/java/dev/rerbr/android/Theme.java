package dev.rerbr.android;

import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/**
 * The look of every screen that is not the game: one dark background, one cyan, plain text buttons.
 *
 * The screens are built in code rather than XML because they are a handful of views each and the values are shared
 * with the touch layout editor; the theme lives here so the start screen and its submenus cannot drift apart.
 */
final class Theme {
    /** The background the whole app uses outside the game. */
    static final int BACKGROUND = 0xFF141218;
    /** The main text colour: warm off-white, so it does not glare on an OLED phone. */
    static final int TEXT = 0xFFF5F3F7;
    /** Secondary text: what is disabled, what is a hint. */
    static final int DIM = 0xFF9A94A3;
    /** The one accent: the start button, the mark, the selected control. */
    static final int CYAN = 0xFF22D3EE;
    /** The start button when it cannot be used. */
    static final int OFF = 0xFF2A2730;

    private Theme() {}

    static int dp(final Context context, final float value) {
        return Math.round(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, value,
                context.getResources().getDisplayMetrics()));
    }

    /** A screen: the column the widgets go in, and the scrolling layout that shows it. */
    static final class Screen {
        final LinearLayout outer;
        final LinearLayout column;

        Screen(final LinearLayout outer, final LinearLayout column) {
            this.outer = outer;
            this.column = column;
        }
    }

    /** A portrait screen with the dark background, its widgets centred across the phone. */
    static Screen screen(final Context context) {
        final LinearLayout column = new LinearLayout(context);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setGravity(Gravity.CENTER_HORIZONTAL);
        final int side = dp(context, 28);
        column.setPadding(side, dp(context, 28), side, dp(context, 28));

        final ScrollView scroll = new ScrollView(context);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(BACKGROUND);
        scroll.addView(column, new ScrollView.LayoutParams(ScrollView.LayoutParams.MATCH_PARENT,
                ScrollView.LayoutParams.WRAP_CONTENT));

        final LinearLayout outer = new LinearLayout(context);
        outer.setOrientation(LinearLayout.VERTICAL);
        outer.setBackgroundColor(BACKGROUND);
        outer.addView(scroll, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        return new Screen(outer, column);
    }

    /** The app's name, centred. */
    static TextView title(final Context context, final String text) {
        final TextView view = new TextView(context);
        view.setText(text);
        view.setTextColor(TEXT);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, 34f);
        view.setGravity(Gravity.CENTER_HORIZONTAL);
        view.setPadding(0, dp(context, 12), 0, dp(context, 4));
        return view;
    }

    /** A submenu's heading, left-aligned like its buttons. */
    static TextView heading(final Context context, final String text) {
        final TextView view = new TextView(context);
        view.setText(text);
        view.setTextColor(TEXT);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, 24f);
        view.setPadding(0, dp(context, 8), 0, dp(context, 16));
        return view;
    }

    /** Body text, centred or not, in the dim colour: hints, reports, what is missing. */
    static TextView body(final Context context, final String text, final boolean centred) {
        final TextView view = new TextView(context);
        view.setText(text);
        view.setTextColor(DIM);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f);
        view.setLineSpacing(dp(context, 4), 1f);
        view.setGravity(centred ? Gravity.CENTER_HORIZONTAL : Gravity.START);
        view.setPadding(0, dp(context, 4), 0, dp(context, 12));
        return view;
    }

    /** The large rounded cyan button: one per screen, the thing the screen is for. */
    static Button primary(final Context context, final String text, final View.OnClickListener click) {
        final Button button = new Button(context);
        button.setText(text);
        button.setAllCaps(false);
        button.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f);
        button.setGravity(Gravity.CENTER);
        button.setOnClickListener(click);
        final int height = dp(context, 56);
        final LinearLayout.LayoutParams params =
                new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, height);
        params.setMargins(0, dp(context, 16), 0, dp(context, 12));
        button.setLayoutParams(params);
        paint(button, true);
        return button;
    }

    /** Shows whether the primary button can be used, and says so with its colour as well as its state. */
    static void paint(final Button button, final boolean on) {
        final GradientDrawable shape = new GradientDrawable();
        shape.setCornerRadius(button.getResources().getDisplayMetrics().density * 28f);
        shape.setColor(on ? CYAN : OFF);
        button.setBackground(shape);
        button.setTextColor(on ? BACKGROUND : DIM);
        button.setEnabled(on);
        button.setAlpha(on ? 1f : 0.7f);
    }

    /** A plain text button: no box, no border, the accent colour. */
    static Button text(final Context context, final String text, final View.OnClickListener click) {
        final Button button = new Button(context);
        button.setText(text);
        button.setAllCaps(false);
        button.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f);
        button.setBackground(null);
        button.setTextColor(CYAN);
        button.setGravity(Gravity.CENTER);
        button.setOnClickListener(click);
        final LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, dp(context, 48));
        button.setLayoutParams(params);
        return button;
    }

    /** A text button that says what it does not do yet, rather than pretending. */
    static Button disabled(final Context context, final String text) {
        final Button button = text(context, text, null);
        button.setTextColor(DIM);
        button.setEnabled(false);
        return button;
    }

    /** A row of label and value, for the read-only lines a submenu shows. */
    static TextView value(final Context context, final String label, final String value) {
        final TextView view = new TextView(context);
        view.setText(label + "\n" + value);
        view.setTextColor(DIM);
        view.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f);
        view.setPadding(0, dp(context, 6), 0, dp(context, 10));
        return view;
    }
}
