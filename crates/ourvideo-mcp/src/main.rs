use ourvideo_mcp::server::Server;
fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let usage = "ourvideo-mcp --project <file.ovproj> | --control-port <port>";
    match args.as_slice() {
        [flag, path] if flag == "--project" => Server::project(path.into())?.run(),
        [flag, port] if flag == "--control-port" => {
            Server::live(port.to_string_lossy().parse()?).run()
        }
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{usage}");
            Ok(())
        }
        _ => anyhow::bail!(usage),
    }
}
