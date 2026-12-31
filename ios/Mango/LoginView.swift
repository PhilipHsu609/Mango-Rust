import SwiftUI

struct LoginView: View {
    @Environment(AppModel.self) private var model
    @State private var address = ""
    @State private var username = ""
    @State private var password = ""
    @State private var problem: String?
    @State private var busy = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("mango.example.com", text: $address)
                        .textContentType(.URL)
                        .keyboardType(.URL)
                        .accessibilityIdentifier("address")
                    TextField("Username", text: $username)
                        .textContentType(.username)
                        .accessibilityIdentifier("username")
                    SecureField("Password", text: $password)
                        .textContentType(.password)
                        .accessibilityIdentifier("password")
                        .onSubmit(logIn)
                } footer: {
                    if let problem { Text(problem).foregroundStyle(Color.problem) }
                }
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()

                Button(action: logIn) {
                    if busy { ProgressView().frame(maxWidth: .infinity) } else { Text("Log in").frame(maxWidth: .infinity) }
                }
                .disabled(busy || address.isEmpty || username.isEmpty || password.isEmpty)
                .accessibilityIdentifier("log-in")
            }
            .scrollContentBackground(.hidden)
            .background(Color.base)
            .navigationTitle("Mango")
        }
        .onAppear { address = model.lastAddress }
    }

    private func logIn() {
        busy = true
        Task {
            do {
                try await model.logIn(address: address, username: username, password: password)
            } catch {
                problem = error.localizedDescription
                password = ""
            }
            busy = false
        }
    }
}
