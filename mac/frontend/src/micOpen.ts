function sameMic(stream: MediaStream, id: string, label: string): boolean {
  const track = stream.getAudioTracks()[0];
  const gotId = track?.getSettings().deviceId || "";
  if (gotId === id) return true;
  const gotLabel = (track?.label || "").trim().toLowerCase();
  const wanted = label.trim().toLowerCase();
  if (!wanted || !gotLabel) return false;
  return gotLabel === wanted || gotLabel.endsWith(wanted) || wanted.endsWith(gotLabel);
}

/** Abre el micrófono pedido. Si hay uno concreto, el audio que vuelve es de ese. */
export async function openChosenMic(deviceId: string): Promise<MediaStream> {
  const id = deviceId.trim();
  let label = "";
  if (id) {
    try {
      const listed = await navigator.mediaDevices.enumerateDevices();
      label = listed.find((item) => item.kind === "audioinput" && item.deviceId === id)?.label || "";
    } catch {
      label = "";
    }
  }
  const attempts: MediaTrackConstraints[] = id
    ? [
        { deviceId: { exact: id }, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
        { deviceId: { ideal: id }, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      ]
    : [{ echoCancellation: true, noiseSuppression: true, autoGainControl: true }];

  let last: unknown = new Error("Invalid constraint");
  for (const audio of attempts) {
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio, video: false });
      if (!id || sameMic(stream, id, label)) return stream;
      const track = stream.getAudioTracks()[0];
      if (track) {
        try {
          await track.applyConstraints({ deviceId: { exact: id } });
          if (sameMic(stream, id, label)) return stream;
        } catch (error) {
          last = error;
        }
      }
      stream.getTracks().forEach((item) => item.stop());
      last = new Error("Invalid constraint");
    } catch (error) {
      last = error;
    }
  }
  throw last instanceof Error ? last : new Error("Invalid constraint");
}
