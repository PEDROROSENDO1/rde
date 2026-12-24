//! Enumeração dos usuários humanos do sistema (`/etc/passwd`).
//!
//! Compartilhada entre o greeter (grade de login) e o Settings (seleção de
//! usuário para ícone de perfil), garantindo o mesmo filtro e a mesma ordem
//! nos dois aplicativos.

use std::collections::HashSet;
use std::fs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemUser {
    pub username: String,
    pub display_name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
}

impl SystemUser {
    /// Inicial exibida quando o usuário não tem uma imagem de perfil própria.
    pub fn initial(&self) -> String {
        self.display_name
            .chars()
            .next()
            .or_else(|| self.username.chars().next())
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "?".to_string())
    }
}

/// Lista os usuários humanos do sistema a partir de `/etc/passwd`,
/// excluindo `root`, contas de sistema e contas sem shell interativo.
pub fn list_human_users() -> Vec<SystemUser> {
    let Ok(passwd) = fs::read_to_string("/etc/passwd") else {
        return Vec::new();
    };
    parse_passwd_users(&passwd)
}

pub fn parse_passwd_users(passwd: &str) -> Vec<SystemUser> {
    let mut users = Vec::new();
    let mut seen = HashSet::new();

    for line in passwd.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(':');
        let (
            Some(name),
            Some(_password),
            Some(uid),
            Some(gid),
            Some(gecos),
            Some(home),
            Some(shell),
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            continue;
        };

        let Ok(uid) = uid.parse::<u32>() else {
            continue;
        };
        let Ok(gid) = gid.parse::<u32>() else {
            continue;
        };

        if uid == 0
            || !(1000..60000).contains(&uid)
            || name.is_empty()
            || name == "root"
            || name == "greeter"
            || name == "nobody"
            || shell.ends_with("nologin")
            || shell.ends_with("false")
            || shell.ends_with("sync")
        {
            continue;
        }

        if !seen.insert(name.to_string()) {
            continue;
        }

        let display_name = gecos
            .split(',')
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(name)
            .to_string();

        users.push(SystemUser {
            username: name.to_string(),
            display_name,
            uid,
            gid,
            home: home.to_string(),
            shell: shell.to_string(),
        });
    }

    users.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
            .then_with(|| a.username.cmp(&b.username))
    });
    users
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_human_non_root_users() {
        let sample = "\
root:x:0:0:root:/root:/bin/bash
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin
greeter:x:970:970:Greeter User:/var/lib/greeter:/usr/sbin/nologin
nobody:x:65534:65534:Nobody:/:/usr/sbin/nologin
alice:x:1000:1000:Alice Silva,,,:/home/alice:/bin/zsh
bob:x:1001:1001::/home/bob:/bin/bash
svc:x:1002:1002:Service:/var/lib/svc:/bin/false
";
        let users = parse_passwd_users(sample);
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].username, "alice");
        assert_eq!(users[0].display_name, "Alice Silva");
        assert_eq!(users[0].uid, 1000);
        assert_eq!(users[0].gid, 1000);
        assert_eq!(users[0].home, "/home/alice");
        assert_eq!(users[0].shell, "/bin/zsh");
        assert_eq!(users[0].initial(), "A");
        assert_eq!(users[1].username, "bob");
        assert_eq!(users[1].display_name, "bob");
        assert_eq!(users[1].initial(), "B");
    }
}
