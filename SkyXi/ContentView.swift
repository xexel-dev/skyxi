import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @StateObject private var model = ProbeModel()
    @State private var importing = false

    var body: some View {
        NavigationStack {
            Form {
                Section("Status") {
                    LabeledContent("Keadaan", value: model.status)
                    LabeledContent("Pairing file", value: model.pairingExists ? "Ada" : "Belum ada")
                    if let countdown = model.countdown {
                        LabeledContent("Hitung mundur", value: "\(countdown)…")
                            .font(.headline)
                    }
                }

                Section("Pairing") {
                    Text("Pindahkan pairing file ke Files > On My iPhone > SkyXi, lalu deteksi. Pencet nama file-nya untuk memakai.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Button("Deteksi file di folder SkyXi") { model.detectFiles() }
                    ForEach(model.detectedFiles) { file in
                        Button {
                            model.useDetected(file)
                        } label: {
                            HStack {
                                Text(file.name)
                                Spacer()
                                Text("\(file.size) byte")
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                    Button("Pilih file manual (picker)") { importing = true }
                    TextField("PIN (kosong = 000000)", text: $model.pinText)
                        .keyboardType(.numberPad)
                    Button("Pairing dari HP ini") { model.pairHere() }
                        .disabled(model.busy)
                    Text("Pairing file RemotePairing, bukan file SideStore/StikDebug. Isinya kunci kontrol HP: jangan dibagikan.")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }

                Section("Koneksi (loopback LocalDevVPN/Clash Mi harus nyala)") {
                    TextField("IP tunnel", text: $model.ip)
                        .keyboardType(.decimalPad)
                        .autocorrectionDisabled()
                    TextField("Port pairing (kosong = otomatis Bonjour)", text: $model.portText)
                        .keyboardType(.numberPad)
                    if model.busy {
                        Button("Batalkan", role: .destructive) { model.cancel() }
                    }
                    if model.connected {
                        Button("Putuskan", role: .destructive) { model.disconnect() }
                    } else {
                        Button("Connect") { model.connect() }
                            .disabled(model.busy)
                    }
                }

                Section("Aksi probe") {
                    Button("Screenshot") { model.takeScreenshot() }
                    Button("Tap tengah (hitung mundur 3 dtk)") { model.tapCenter() }
                    Button("Swipe up") { model.swipeUp() }
                    Button("Home") { model.home() }
                    Button("Buka Kalkulator") { model.openCalculator() }
                    TextField("Teks uji", text: $model.typeText)
                        .autocorrectionDisabled()
                    Button("Ketik teks uji (hitung mundur 3 dtk)") { model.typeTestText() }
                }
                .disabled(model.busy || !model.connected)

                if let shot = model.screenshot {
                    Section("Screenshot\(model.screenshotMs.map { " (\($0) ms)" } ?? "")") {
                        Image(uiImage: shot)
                            .resizable()
                            .scaledToFit()
                    }
                }

                if !model.services.isEmpty {
                    Section("Layanan RSD (\(model.services.count))") {
                        ForEach(model.services, id: \.self) { name in
                            Text(name).font(.footnote.monospaced())
                        }
                    }
                }

                Section("Log") {
                    Button("Salin log") { model.copyLog() }
                    Text(model.logText.isEmpty ? "—" : model.logText)
                        .font(.footnote.monospaced())
                        .textSelection(.enabled)
                }
            }
            .navigationTitle("SkyXi Probe")
            .onAppear { model.detectFiles() }
            .fileImporter(isPresented: $importing, allowedContentTypes: [.data]) { result in
                if case .success(let url) = result {
                    model.importPairing(from: url)
                }
            }
        }
    }
}
