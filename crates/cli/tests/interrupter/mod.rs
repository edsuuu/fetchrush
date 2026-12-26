//! O Ctrl-C do terminal, mandado de fora do processo.

#[cfg(unix)]
pub struct Interrupter;

#[cfg(unix)]
impl Interrupter {
    pub fn start() -> Self {
        Self
    }

    pub fn interrupt(&mut self, process: u32) {
        let sent = std::process::Command::new("kill").args(["-INT", &process.to_string()]).status();
        assert!(sent.unwrap().success());
    }
}

/// No Windows, o Ctrl-C é do console: só o manda quem está ligado ao mesmo que o processo, e isso pede
/// a API do sistema. O PowerShell a chama sem `unsafe` aqui, e abre antes para o sinal sair na hora.
#[cfg(windows)]
pub struct Interrupter {
    shell: std::process::Child,
    requests: std::process::ChildStdin,
    answers: std::sync::mpsc::Receiver<String>,
}

#[cfg(windows)]
const SHELL: &str = r#"
$console = Add-Type -PassThru -Namespace Fetchrush -Name Console -MemberDefinition '
    [DllImport("kernel32.dll")] public static extern bool FreeConsole();
    [DllImport("kernel32.dll")] public static extern bool AttachConsole(uint process);
    [DllImport("kernel32.dll")] public static extern bool SetConsoleCtrlHandler(IntPtr handler, bool add);
    [DllImport("kernel32.dll")] public static extern bool GenerateConsoleCtrlEvent(uint signal, uint group);
'
[Console]::Out.WriteLine('ready')
while ($process = [Console]::In.ReadLine()) {
    [void]$console::FreeConsole()
    $attached = $console::AttachConsole($process)
    # Sem isto, o sinal também derrubaria este PowerShell.
    [void]$console::SetConsoleCtrlHandler([IntPtr]::Zero, $true)
    $sent = $attached -and $console::GenerateConsoleCtrlEvent(0, 0)
    [Console]::Out.WriteLine($(if ($sent) { 'sent' } else { 'failed' }))
}
"#;

#[cfg(windows)]
impl Interrupter {
    pub fn start() -> Self {
        use std::io::BufRead;
        use std::process::{Command, Stdio};

        let mut shell = Command::new("powershell");
        // Sem `-InputFormat None`, o próprio PowerShell lê a entrada e o pedido não chega ao `ReadLine`.
        shell.args(["-NoProfile", "-NonInteractive", "-InputFormat", "None", "-Command", SHELL]);
        shell.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut shell = own_console(&mut shell).spawn().unwrap();
        let requests = shell.stdin.take().unwrap();
        let lines = std::io::BufReader::new(shell.stdout.take().unwrap()).lines();
        let (sender, answers) = std::sync::mpsc::channel();
        // Lida à parte para a espera ter prazo: um PowerShell mudo prenderia o teste até o fim do CI.
        std::thread::spawn(move || lines.map_while(Result::ok).try_for_each(|line| sender.send(line)));
        let interrupter = Self { shell, requests, answers };
        assert_eq!(interrupter.answer(), "ready", "o PowerShell não abriu");
        interrupter
    }

    pub fn interrupt(&mut self, process: u32) {
        use std::io::Write;

        writeln!(self.requests, "{process}").unwrap();
        assert_eq!(self.answer(), "sent", "o Ctrl-C não chegou ao processo {process}");
    }

    fn answer(&self) -> String {
        let answer = self.answers.recv_timeout(std::time::Duration::from_secs(60));
        answer.unwrap_or_else(|error| format!("sem resposta do PowerShell: {error}"))
    }
}

#[cfg(windows)]
impl Drop for Interrupter {
    fn drop(&mut self) {
        let _ = self.shell.kill();
        let _ = self.shell.wait();
    }
}

/// Um console só dele e sem janela: o Ctrl-C de um teste não chega aos outros nem ao `cargo`.
#[cfg(windows)]
pub fn own_console(command: &mut std::process::Command) -> &mut std::process::Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW)
}

#[cfg(unix)]
pub fn own_console(command: &mut std::process::Command) -> &mut std::process::Command {
    command
}
