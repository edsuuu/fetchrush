# Segurança

Achou uma falha? Não abra issue pública. Na aba **Security** do repositório, use **Report a vulnerability** e conte os passos para reproduzir, a versão e o sistema.

Só a versão mais nova recebe correção.

## O que conta

- Arquivo gravado fora da pasta escolhida, por causa de nome vindo da URL ou de cabeçalho.
- Arquivo final diferente do que o servidor entregou, sem erro.
- Uma página web conseguindo chamar a API local, ou o token saindo do computador.
- Certificado inválido aceito.

## Fora do escopo

Um programa que já roda com o seu usuário pode ler o token da API: isso é esperado.
