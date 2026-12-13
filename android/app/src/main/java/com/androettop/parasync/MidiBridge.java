package com.androettop.parasync;

import android.content.Context;
import android.content.pm.PackageManager;
import android.media.midi.MidiDevice;
import android.media.midi.MidiDeviceInfo;
import android.media.midi.MidiManager;
import android.media.midi.MidiOutputPort;
import android.media.midi.MidiReceiver;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.util.Log;

import java.io.IOException;
import java.util.LinkedHashMap;
import java.util.Map;

/**
 * Opens every MIDI device that sends notes (USB kits, interfaces, paired
 * Bluetooth MIDI) and forwards their messages to the native side.
 */
public final class MidiBridge {
    private static final String TAG = "ParaSyncMidi";

    private static native void nativeMessage(int status, int data1, int data2);

    /** One device name per line. */
    private static native void nativeDevices(String names);

    private static MidiBridge instance;

    private final MidiManager manager;
    private final Handler handler;
    private final Map<Integer, Opened> opened = new LinkedHashMap<>();

    private static final class Opened {
        final String name;
        final MidiDevice device;
        final MidiOutputPort[] ports;

        Opened(String name, MidiDevice device, MidiOutputPort[] ports) {
            this.name = name;
            this.device = device;
            this.ports = ports;
        }
    }

    /** Starts watching MIDI devices. Safe to call more than once. */
    public static synchronized void start(Context context) {
        if (instance != null
                || !context.getPackageManager().hasSystemFeature(PackageManager.FEATURE_MIDI)) {
            return;
        }
        MidiManager manager = (MidiManager) context.getSystemService(Context.MIDI_SERVICE);
        if (manager != null) {
            instance = new MidiBridge(manager);
        }
    }

    private MidiBridge(MidiManager manager) {
        this.manager = manager;
        HandlerThread thread = new HandlerThread("midi");
        thread.start();
        this.handler = new Handler(thread.getLooper());
        manager.registerDeviceCallback(new MidiManager.DeviceCallback() {
            @Override
            public void onDeviceAdded(MidiDeviceInfo info) {
                open(info);
            }

            @Override
            public void onDeviceRemoved(MidiDeviceInfo info) {
                close(info.getId());
            }
        }, handler);
        handler.post(() -> {
            for (MidiDeviceInfo info : manager.getDevices()) {
                open(info);
            }
        });
    }

    private void open(MidiDeviceInfo info) {
        // Output ports are the ones that send notes to us.
        if (info.getOutputPortCount() == 0 || opened.containsKey(info.getId())) {
            return;
        }
        manager.openDevice(info, device -> {
            if (device == null) {
                return;
            }
            MidiOutputPort[] ports = new MidiOutputPort[info.getOutputPortCount()];
            for (int i = 0; i < ports.length; i++) {
                ports[i] = device.openOutputPort(i);
                if (ports[i] != null) {
                    ports[i].connect(new Receiver());
                }
            }
            opened.put(info.getId(), new Opened(nameOf(info), device, ports));
            publish();
        }, handler);
    }

    private void close(int id) {
        Opened device = opened.remove(id);
        if (device == null) {
            return;
        }
        try {
            for (MidiOutputPort port : device.ports) {
                if (port != null) {
                    port.close();
                }
            }
            device.device.close();
        } catch (IOException e) {
            Log.w(TAG, "closing " + device.name, e);
        }
        publish();
    }

    private void publish() {
        StringBuilder names = new StringBuilder();
        for (Opened device : opened.values()) {
            names.append(device.name).append('\n');
        }
        nativeDevices(names.toString());
    }

    private static String nameOf(MidiDeviceInfo info) {
        Bundle properties = info.getProperties();
        String name = properties.getString(MidiDeviceInfo.PROPERTY_NAME);
        if (name == null) {
            name = properties.getString(MidiDeviceInfo.PROPERTY_PRODUCT);
        }
        return name != null ? name : "MIDI device " + info.getId();
    }

    /** Splits the byte stream into channel messages (with running status). */
    private static final class Receiver extends MidiReceiver {
        private int running;

        @Override
        public void onSend(byte[] data, int offset, int count, long timestamp) {
            int end = offset + count;
            int i = offset;
            while (i < end) {
                int b = data[i] & 0xff;
                if (b >= 0xf8) {
                    // Real-time messages can appear anywhere.
                    i++;
                    continue;
                }
                if (b >= 0xf0) {
                    // System messages cancel running status; their data is skipped.
                    running = 0;
                    i++;
                    continue;
                }
                if (b >= 0x80) {
                    running = b;
                    i++;
                } else if (running == 0) {
                    i++;
                    continue;
                }
                int type = running & 0xf0;
                int length = type == 0xc0 || type == 0xd0 ? 1 : 2;
                if (i + length > end) {
                    break;
                }
                int data1 = data[i] & 0xff;
                int data2 = length == 2 ? data[i + 1] & 0xff : 0;
                nativeMessage(running, data1, data2);
                i += length;
            }
        }
    }
}
