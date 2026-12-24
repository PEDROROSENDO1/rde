//! Filesystem virtual em memória usado pelo terminal do RDE.
//!
//! A árvore é compartilhada entre as abas (`Arc<Mutex<VirtualFs>>` no app),
//! mas cada aba mantém o próprio `cwd`. Todos os caminhos são normalizados
//! para a forma absoluta (`/home/user/...`), sem `.` nem `..`.

use std::collections::BTreeMap;

/// Diretório inicial de toda nova aba.
pub const HOME: &str = "/home/user";

#[derive(Debug, Clone)]
pub struct VirtualFs {
    root: Dir,
}

type Dir = BTreeMap<String, Node>;

#[derive(Debug, Clone)]
enum Node {
    Dir(Dir),
    File(String),
}

impl Node {
    fn is_dir(&self) -> bool {
        matches!(self, Self::Dir(_))
    }
}

impl Default for VirtualFs {
    fn default() -> Self {
        Self::new()
    }
}

impl VirtualFs {
    /// Cria o filesystem virtual padrão com diretórios e arquivos de exemplo.
    pub fn new() -> Self {
        let mut home = Dir::new();
        home.insert("Documents".into(), Node::Dir(Dir::new()));
        home.insert("Downloads".into(), Node::Dir(Dir::new()));

        let mut projects = Dir::new();
        projects.insert(
            "hello.rs".into(),
            Node::File("fn main() {\n    println!(\"Olá, RocketDesktop!\");\n}\n".into()),
        );
        home.insert("Projects".into(), Node::Dir(projects));
        home.insert(
            "README.txt".into(),
            Node::File(
                "Bem-vindo ao terminal do RocketDesktop!\n\
                 Este é um filesystem virtual em memória.\n\
                 Digite `help` para ver os comandos disponíveis.\n"
                    .into(),
            ),
        );
        home.insert(
            "notas.txt".into(),
            Node::File("Lembrar: testar o editor de texto do RDE.\n".into()),
        );

        let mut user = Dir::new();
        user.insert("user".into(), Node::Dir(home));

        let mut etc = Dir::new();
        etc.insert(
            "motd".into(),
            Node::File("RocketDesktop · terminal virtual\n".into()),
        );

        let mut root = Dir::new();
        root.insert("etc".into(), Node::Dir(etc));
        root.insert("home".into(), Node::Dir(user));

        Self { root }
    }

    /// Lista o conteúdo de um diretório (ou o nome de um arquivo).
    pub fn list(&self, cwd: &str, arg: &str) -> Result<Vec<String>, String> {
        let arg = arg.trim();
        let target = if arg.is_empty() { cwd } else { arg };
        let path = resolve(cwd, target);
        let node = self.node(&path).ok_or_else(|| {
            format!("ls: não foi possível acessar '{target}': Arquivo ou diretório inexistente")
        })?;

        match node {
            Node::File(_) => Ok(vec![basename(&path).to_string()]),
            Node::Dir(dir) => Ok(dir
                .iter()
                .map(|(name, node)| {
                    if node.is_dir() {
                        format!("{name}/")
                    } else {
                        name.clone()
                    }
                })
                .collect()),
        }
    }

    /// Muda para `target` (relativo ao `cwd` ou absoluto) e devolve o novo caminho.
    pub fn change_dir(&self, cwd: &str, target: &str) -> Result<String, String> {
        let target = target.trim();
        let target = if target.is_empty() { HOME } else { target };
        let path = resolve(cwd, target);

        match self.node(&path) {
            Some(Node::Dir(_)) => Ok(path),
            Some(Node::File(_)) => Err(format!("cd: {target}: Não é um diretório")),
            None => Err(format!("cd: {target}: Arquivo ou diretório inexistente")),
        }
    }

    /// Lê o conteúdo de um arquivo.
    pub fn read_file(&self, cwd: &str, target: &str) -> Result<String, String> {
        let target = target.trim();
        if target.is_empty() {
            return Err("cat: faltou o nome do arquivo".into());
        }
        let path = resolve(cwd, target);
        match self.node(&path) {
            Some(Node::File(contents)) => Ok(contents.clone()),
            Some(Node::Dir(_)) => Err(format!("cat: {target}: É um diretório")),
            None => Err(format!("cat: {target}: Arquivo ou diretório inexistente")),
        }
    }

    /// Cria um diretório (o diretório pai precisa existir).
    pub fn make_dir(&mut self, cwd: &str, target: &str) -> Result<(), String> {
        let target = target.trim();
        if target.is_empty() {
            return Err("mkdir: faltou o nome do diretório".into());
        }
        let path = resolve(cwd, target);
        let (parent, name) = split_parent(&path);
        let parent_dir = self.dir_mut(&parent).ok_or_else(|| {
            format!("mkdir: não foi possível criar '{target}': diretório pai inexistente")
        })?;

        if parent_dir.contains_key(&name) {
            return Err(format!(
                "mkdir: não foi possível criar '{target}': já existe"
            ));
        }
        parent_dir.insert(name, Node::Dir(Dir::new()));
        Ok(())
    }

    /// Cria um arquivo vazio (ou mantém o arquivo existente).
    pub fn touch(&mut self, cwd: &str, target: &str) -> Result<(), String> {
        let target = target.trim();
        if target.is_empty() {
            return Err("touch: faltou o nome do arquivo".into());
        }
        let path = resolve(cwd, target);
        let (parent, name) = split_parent(&path);
        let parent_dir = self.dir_mut(&parent).ok_or_else(|| {
            format!("touch: não foi possível criar '{target}': diretório pai inexistente")
        })?;

        match parent_dir.get(&name) {
            Some(Node::Dir(_)) => Err(format!("touch: {target}: É um diretório")),
            Some(Node::File(_)) => Ok(()),
            None => {
                parent_dir.insert(name, Node::File(String::new()));
                Ok(())
            }
        }
    }

    fn node(&self, path: &str) -> Option<&Node> {
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        lookup(&self.root, &parts)
    }

    fn dir_mut(&mut self, path: &str) -> Option<&mut Dir> {
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        lookup_dir_mut(&mut self.root, &parts)
    }
}

fn lookup<'a>(dir: &'a Dir, parts: &[&str]) -> Option<&'a Node> {
    let (first, rest) = parts.split_first()?;
    let node = dir.get(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        match node {
            Node::Dir(next) => lookup(next, rest),
            Node::File(_) => None,
        }
    }
}

fn lookup_dir_mut<'a>(dir: &'a mut Dir, parts: &[&str]) -> Option<&'a mut Dir> {
    let Some((first, rest)) = parts.split_first() else {
        return Some(dir);
    };
    match dir.get_mut(*first)? {
        Node::Dir(next) => lookup_dir_mut(next, rest),
        Node::File(_) => None,
    }
}

/// Resolve `target` em relação a `cwd` e normaliza `.` / `..`.
pub fn resolve(cwd: &str, target: &str) -> String {
    let expanded = if target == "~" {
        HOME.to_string()
    } else if let Some(rest) = target.strip_prefix("~/") {
        format!("{HOME}/{rest}")
    } else {
        target.to_string()
    };

    let combined = if expanded.starts_with('/') {
        expanded
    } else {
        format!("{cwd}/{expanded}")
    };

    let mut parts: Vec<&str> = Vec::new();
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }

    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

fn split_parent(path: &str) -> (String, String) {
    match path.rfind('/') {
        Some(0) => ("/".to_string(), path[1..].to_string()),
        Some(index) => (path[..index].to_string(), path[index + 1..].to_string()),
        None => ("/".to_string(), path.to_string()),
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_and_parent_paths() {
        assert_eq!(resolve(HOME, "Projects"), "/home/user/Projects");
        assert_eq!(resolve(HOME, "../user/Documents"), "/home/user/Documents");
        assert_eq!(resolve(HOME, "../../.."), "/");
        assert_eq!(resolve(HOME, "~/notas.txt"), "/home/user/notas.txt");
        assert_eq!(resolve(HOME, "/etc/motd"), "/etc/motd");
    }

    #[test]
    fn lists_cats_and_changes_directory() {
        let fs = VirtualFs::new();
        let entries = fs.list(HOME, "").unwrap();
        assert!(entries.contains(&"Projects/".to_string()));
        assert!(entries.contains(&"README.txt".to_string()));

        let text = fs.read_file(HOME, "notas.txt").unwrap();
        assert!(text.contains("editor"));

        let projects = fs.change_dir(HOME, "Projects").unwrap();
        assert_eq!(projects, "/home/user/Projects");
        assert!(fs.change_dir(HOME, "README.txt").is_err());
        assert!(fs.change_dir(HOME, "nao-existe").is_err());
    }

    #[test]
    fn creates_directories_and_files() {
        let mut fs = VirtualFs::new();
        fs.make_dir(HOME, "tmp").unwrap();
        assert!(fs.make_dir(HOME, "tmp").is_err());
        fs.touch(HOME, "tmp/novo.txt").unwrap();
        assert_eq!(fs.read_file(HOME, "tmp/novo.txt").unwrap(), "");
        assert!(fs.touch(HOME, "tmp").is_err());
        assert!(fs.make_dir(HOME, "ausente/filho").is_err());
    }
}
