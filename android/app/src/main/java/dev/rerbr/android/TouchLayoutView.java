package dev.rerbr.android;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.RectF;
import android.view.MotionEvent;
import android.view.View;

/**
 * The touch layout as the game will see it, dragged and resized by thumb.
 *
 * The boxes are fractions of the screen, exactly the numbers the native side reads, so what is moved here is what the
 * game uses: the view's own size is the only thing that differs, and it scales.
 */
final class TouchLayoutView extends View {
    /** Told when a box is moved or resized, with its new fractions. */
    interface Listener {
        void onChanged();
    }

    static final String[] NAMES = {"Brake", "Throttle", "Handbrake"};
    static final String[] KEYS = {"brake", "throttle", "handbrake"};
    static final float[][] DEFAULT = {
        {0.55f, 0.0f, 0.45f, 0.5f},
        {0.55f, 0.5f, 0.45f, 0.5f},
        {0.44f, 0.0f, 0.12f, 0.2f},
    };

    private final float[][] boxes = new float[3][4];
    private float steering = 0.45f;
    private int selected = 1;
    private float downX;
    private float downY;
    private float[] downBox;
    private int dragging = -1;
    private Listener listener;

    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint line = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint label = new Paint(Paint.ANTI_ALIAS_FLAG);

    TouchLayoutView(final Context context) {
        super(context);
        for (int i = 0; i < boxes.length; i++) {
            System.arraycopy(DEFAULT[i], 0, boxes[i], 0, 4);
        }
        line.setStyle(Paint.Style.STROKE);
        line.setStrokeWidth(Theme.dp(context, 2));
        line.setColor(Theme.CYAN);
        label.setColor(Theme.TEXT);
        label.setTextSize(Theme.dp(context, 11));
        setBackgroundColor(0xFF1E1B22);
    }

    void setListener(final Listener listener) {
        this.listener = listener;
    }

    float[] box(final int which) {
        return boxes[which];
    }

    int selected() {
        return selected;
    }

    void setSelected(final int which) {
        selected = which;
        invalidate();
    }

    void setSteering(final float share) {
        steering = share;
        invalidate();
    }

    /** Resizes the selected box around its centre, keeping it on the screen. */
    void resize(final float width, final float height) {
        final float[] box = boxes[selected];
        final float centreX = box[0] + box[2] / 2f;
        final float centreY = box[1] + box[3] / 2f;
        box[2] = Math.min(width, 0.6f);
        box[3] = Math.min(height, 0.6f);
        box[0] = clamp(centreX - box[2] / 2f, 0f, 1f - box[2]);
        box[1] = clamp(centreY - box[3] / 2f, 0f, 1f - box[3]);
        invalidate();
        changed();
    }

    void restoreDefaults() {
        for (int i = 0; i < boxes.length; i++) {
            System.arraycopy(DEFAULT[i], 0, boxes[i], 0, 4);
        }
        steering = 0.45f;
        selected = 1;
        invalidate();
        changed();
    }

    private void changed() {
        if (listener != null) {
            listener.onChanged();
        }
    }

    private static float clamp(final float value, final float low, final float high) {
        return Math.max(low, Math.min(high, value));
    }

    @Override
    protected void onDraw(final Canvas canvas) {
        final float width = getWidth();
        final float height = getHeight();
        if (width <= 0 || height <= 0) {
            return;
        }
        fill.setColor(0x3322D3EE);
        canvas.drawRect(0, 0, width * steering, height, fill);
        label.setColor(Theme.DIM);
        canvas.drawText("steering", Theme.dp(getContext(), 6), height - Theme.dp(getContext(), 6), label);

        for (int i = 0; i < boxes.length; i++) {
            final float[] box = boxes[i];
            final RectF rect = new RectF(box[0] * width, box[1] * height, (box[0] + box[2]) * width,
                    (box[1] + box[3]) * height);
            fill.setColor(i == selected ? 0x5522D3EE : 0x33141418);
            canvas.drawRect(rect, fill);
            line.setColor(i == selected ? Theme.CYAN : Theme.DIM);
            canvas.drawRect(rect, line);
            label.setColor(Theme.TEXT);
            canvas.drawText(NAMES[i], rect.left + Theme.dp(getContext(), 6), rect.top + Theme.dp(getContext(), 16),
                    label);
        }
    }

    @Override
    public boolean onTouchEvent(final MotionEvent event) {
        final float width = getWidth();
        final float height = getHeight();
        final float x = event.getX() / width;
        final float y = event.getY() / height;
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                dragging = under(x, y);
                if (dragging >= 0) {
                    selected = dragging;
                    downX = x;
                    downY = y;
                    downBox = boxes[dragging].clone();
                    invalidate();
                }
                return true;
            case MotionEvent.ACTION_MOVE:
                if (dragging >= 0) {
                    final float[] box = boxes[dragging];
                    box[0] = clamp(downBox[0] + (x - downX), 0f, 1f - box[2]);
                    box[1] = clamp(downBox[1] + (y - downY), 0f, 1f - box[3]);
                    invalidate();
                    changed();
                }
                return true;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                dragging = -1;
                return true;
            default:
                return super.onTouchEvent(event);
        }
    }

    /** The topmost box under the point, or the nearest one when the point is outside them all. */
    private int under(final float x, final float y) {
        for (int i = boxes.length - 1; i >= 0; i--) {
            final float[] box = boxes[i];
            if (x >= box[0] && x <= box[0] + box[2] && y >= box[1] && y <= box[1] + box[3]) {
                return i;
            }
        }
        int nearest = 0;
        float best = Float.MAX_VALUE;
        for (int i = 0; i < boxes.length; i++) {
            final float dx = x - (boxes[i][0] + boxes[i][2] / 2f);
            final float dy = y - (boxes[i][1] + boxes[i][3] / 2f);
            final float distance = dx * dx + dy * dy;
            if (distance < best) {
                best = distance;
                nearest = i;
            }
        }
        return nearest;
    }

    /** The boxes as `x,y,w,h` for the settings file. */
    String line(final int which) {
        final float[] box = boxes[which];
        return String.format(java.util.Locale.US, "%.3f,%.3f,%.3f,%.3f", box[0], box[1], box[2], box[3]);
    }

    /** Reads the boxes back from the settings file, so the view shows what the game will use. */
    void load(final java.io.File file) {
        for (int i = 0; i < boxes.length; i++) {
            final String[] parts = Settings.get(file, KEYS[i], "").split(",");
            if (parts.length != 4) {
                continue;
            }
            try {
                for (int part = 0; part < 4; part++) {
                    boxes[i][part] = Float.parseFloat(parts[part].trim());
                }
            } catch (NumberFormatException e) {
                System.arraycopy(DEFAULT[i], 0, boxes[i], 0, 4);
            }
        }
        steering = Settings.number(file, "steering_share", 0.45f);
        invalidate();
    }
}
