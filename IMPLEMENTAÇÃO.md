# Projeto: Reimplementação do DBeaver Community Edition em Rust

## 1. Contexto e objetivo

Estou desenvolvendo uma aplicação desktop de gerenciamento de bancos de dados, utilizando Rust e GPUI (GPU-accelerated UI framework).

O objetivo é realizar uma engenharia reversa funcional e visual do DBeaver Community Edition (CE), desenvolvendo uma alternativa nativa em Rust, com arquitetura moderna, desempenho elevado e experiência de usuário profissional.

A aplicação deve buscar a maior paridade funcional possível com o DBeaver Community Edition.

**Não quero apenas uma interface visual semelhante. Quero implementar as funcionalidades reais de um cliente SQL profissional.**

Utilize o DBeaver Community Edition como referência para estudar, identificar e reproduzir seus recursos, comportamentos, fluxos de trabalho e organização da interface.

Não copie código proprietário ou utilize componentes licenciados de maneira incompatível. A implementação deve ser original e respeitar as licenças dos projetos utilizados.

---

## 2. Tecnologias obrigatórias

- Linguagem: Rust.
- Interface gráfica: GPUI.
- Ícones: Remix Icon.
- Tema visual: identidade laranja.
- Comunicação com bancos: drivers e bibliotecas adequados para cada SGBD.
- Arquitetura modular, desacoplada e extensível.
- Operações de banco de dados assíncronas, sem bloquear a interface.
- Persistência local das configurações e conexões.

Priorize bibliotecas Rust maduras, com boa manutenção e compatibilidade com a arquitetura escolhida.

Não introduza Electron, Tauri, WebView ou frameworks frontend web. A aplicação deve ser construída utilizando GPUI nativamente.

---

## 3. Identidade visual e design system

Desenvolva uma interface moderna, profissional e consistente.

### Identidade

A cor principal da aplicação será laranja.

Sugestão de paleta:

- Primary: #F97316
- Primary Hover: #EA580C
- Primary Soft: #FFF0E5
- Background: #111111
- Surface: #191919
- Surface Elevated: #222222
- Border: #303030
- Text Primary: #F5F5F5
- Text Secondary: #A3A3A3
- Success: #22C55E
- Warning: #EAB308
- Error: #EF4444

Implemente suporte a:
- Dark Theme.
- Light Theme.
- Temas personalizáveis futuramente.

### Ícones

Utilize exclusivamente Remix Icon como biblioteca principal de ícones.

Referência: https://remixicon.com/

Utilize os ícones adequados para cada funcionalidade, mantendo consistência de tamanho, alinhamento e estilo.

Não utilize emojis como ícones da interface.

### Interface

A estrutura principal deve conter:

1. Menu superior (Menu Bar).
2. Barra de ferramentas principal.
3. Database Navigator lateral.
4. Área central com sistema de abas.
5. SQL Editor.
6. Painéis inferiores para resultados, logs e mensagens.
7. Status Bar.
8. Painéis redimensionáveis.
9. Command Palette.
10. Sistema de atalhos de teclado.

A interface deve ser responsiva ao redimensionamento da janela, com painéis recolhíveis e redimensionáveis.

---

## 4. Funcionalidades que devem ser implementadas

O projeto deverá buscar paridade com os recursos do DBeaver Community Edition.

### 4.1. Gerenciamento de conexões

Implementar:

- Criar conexão.
- Editar conexão.
- Excluir conexão.
- Duplicar conexão.
- Testar conexão.
- Abrir e fechar conexão.
- Reconectar automaticamente.
- Configurar host, porta, usuário e senha.
- Configurar SSL/TLS.
- Configurar SSH Tunnel.
- Configurar propriedades específicas do driver.
- Configurar timeouts.
- Configurar parâmetros de conexão.
- Salvar credenciais de maneira segura.
- Organizar conexões em pastas.
- Favoritar conexões.
- Importar e exportar configurações.
- Suporte a múltiplas conexões simultâneas.
- Histórico de conexões.

Criar um sistema de drivers extensível.

### 4.2. Suporte a bancos de dados

Planejar suporte aos seguintes SGBDs:

- PostgreSQL.
- MySQL.
- MariaDB.
- SQLite.
- Microsoft SQL Server.
- Oracle Database.
- Firebird.
- CockroachDB.
- DuckDB.
- H2.

Cada banco deverá possuir uma camada de compatibilidade própria, abstraindo diferenças de SQL, metadados, tipos de dados e operações.

Não assuma que todos os bancos possuem as mesmas funcionalidades.

Implementar uma arquitetura de drivers que permita adicionar novos bancos futuramente.

### 4.3. Database Navigator

Implementar um explorador completo de bancos de dados em árvore.

Exibir:

- Conexões.
- Databases.
- Schemas.
- Tables.
- Views.
- Materialized Views.
- Columns.
- Indexes.
- Primary Keys.
- Foreign Keys.
- Constraints.
- Sequences.
- Triggers.
- Functions.
- Procedures.
- Events.
- Roles.
- Users.
- Extensions.

Funcionalidades:

- Expandir e recolher nós.
- Atualizar metadados.
- Busca de objetos.
- Filtros.
- Favoritos.
- Context Menu.
- Renomear objetos.
- Excluir objetos.
- Criar objetos.
- Abrir propriedades.
- Copiar nome e SQL.
- Drag and Drop quando aplicável.

A árvore deverá carregar informações sob demanda para evitar consultas desnecessárias e problemas de desempenho.

### 4.4. SQL Editor

O SQL Editor é um dos componentes mais importantes da aplicação.

Implementar:

- Editor de múltiplas abas.
- Syntax Highlighting.
- Autocomplete.
- IntelliSense para SQL.
- Sugestões de tabelas e colunas.
- Sugestões de funções.
- Identificação de erros.
- Numeração de linhas.
- Seleção de múltiplas linhas.
- Múltiplos cursores, se suportado.
- Busca e substituição.
- Comentários de código.
- Formatação automática de SQL.
- Executar consulta.
- Executar instrução atual.
- Executar script completo.
- Cancelar execução.
- Execução de múltiplas instruções.
- Histórico de consultas.
- Salvamento de scripts.
- Abrir e salvar arquivos SQL.
- Atalhos de teclado configuráveis.
- Parâmetros de consulta.
- Configuração de delimitadores.
- Configuração de encoding.
- Exibição de tempo de execução.
- Exibição de mensagens do banco.
- Suporte a diferentes dialetos SQL.

Implementar também:
- SQL Templates.
- Snippets.
- SQL Formatter.
- Code Folding.
- Auto Indentation.
- Bracket Matching.
- Find Usages quando aplicável.

### 4.5. Data Grid

Implementar um visualizador e editor de dados profissional.

Funcionalidades:

- Visualizar registros.
- Paginação.
- Carregamento incremental.
- Ordenação por coluna.
- Filtros.
- Busca de registros.
- Edição inline.
- Inserir registro.
- Excluir registro.
- Duplicar registro.
- Salvar alterações.
- Descartar alterações.
- Copiar células.
- Copiar linhas.
- Copiar como SQL INSERT.
- Copiar como CSV.
- Exportar dados.
- Importar dados.
- Redimensionar colunas.
- Reordenar colunas.
- Ocultar colunas.
- Fixar colunas.
- Exibir NULL.
- Exibir tipos de dados.
- Visualizar dados binários.
- Visualizar JSON.
- Visualizar XML.
- Visualizar imagens armazenadas no banco.

Implementar controle de alterações pendentes e transações.

### 4.6. Database Structure Editor

Criar uma interface para visualizar e editar estruturas de bancos de dados.

Implementar:

- Criar tabelas.
- Alterar tabelas.
- Excluir tabelas.
- Criar colunas.
- Alterar colunas.
- Excluir colunas.
- Definir tipos de dados.
- Definir valores default.
- Definir NOT NULL.
- Definir PRIMARY KEY.
- Definir FOREIGN KEY.
- Criar índices.
- Criar constraints.
- Visualizar relacionamentos.
- Visualizar propriedades dos objetos.
- Gerar SQL DDL.
- Aplicar alterações no banco.

Antes de executar operações destrutivas, solicitar confirmação.

### 4.7. ER Diagram

Implementar ferramenta de diagramas entidade-relacionamento.

Funcionalidades:

- Visualizar tabelas.
- Visualizar relacionamentos.
- Exibir colunas.
- Exibir chaves primárias.
- Exibir chaves estrangeiras.
- Organizar automaticamente o diagrama.
- Movimentar tabelas.
- Zoom.
- Pan.
- Seleção de objetos.
- Exportar diagrama.
- Gerar diagramas a partir de schemas.
- Adicionar tabelas manualmente.

### 4.8. Data Transfer

Criar sistema completo de importação e exportação.

Formatos:

- CSV.
- JSON.
- XML.
- XLSX.
- SQL.
- TXT.
- Parquet, quando aplicável.

Funcionalidades:

- Exportar tabelas.
- Exportar consultas.
- Importar arquivos.
- Mapear colunas.
- Configurar delimitadores.
- Configurar encoding.
- Definir tratamento de NULL.
- Configurar batch size.
- Exibir progresso.
- Cancelar operações.
- Exibir relatório de execução.
- Transferir dados entre conexões.

### 4.9. Query Manager e histórico

Implementar:

- Histórico de SQL executado.
- Data e horário.
- Conexão utilizada.
- Tempo de execução.
- Quantidade de registros.
- Status da execução.
- Filtro por conexão.
- Busca no histórico.
- Reexecutar consulta.
- Copiar SQL.
- Limpar histórico.

### 4.10. Monitoramento e ferramentas

Implementar:

- Database Sessions.
- Process List.
- Locks.
- Transactions.
- Execution Plans.
- Query Statistics.
- Server Information.
- Database Statistics.
- Logs.
- Console de mensagens.
- Monitoramento de execução.

Os recursos devem respeitar as capacidades e permissões de cada SGBD.

### 4.11. Gerenciamento de usuários e permissões

Implementar quando suportado pelo banco:

- Listar usuários.
- Criar usuários.
- Alterar usuários.
- Excluir usuários.
- Gerenciar roles.
- Gerenciar grants.
- Visualizar permissões.
- Conceder privilégios.
- Revogar privilégios.

### 4.12. Preferências e configurações

Criar uma tela de configurações organizada por categorias:

- General.
- Appearance.
- Editors.
- SQL Editor.
- Database.
- Connections.
- Drivers.
- Data Formats.
- Data Transfer.
- Security.
- Network.
- Keyboard Shortcuts.
- Notifications.

Permitir persistência das configurações entre inicializações.

---

## 5. Arquitetura do projeto

A aplicação deve possuir uma arquitetura modular.

Separar claramente:

1. Core: regras centrais da aplicação.
2. UI: componentes e telas GPUI.
3. Database: abstrações de banco de dados.
4. Drivers: implementações específicas de cada SGBD.
5. SQL: parser, formatter e recursos de edição.
6. Connection Manager: gerenciamento de conexões.
7. Metadata: introspecção dos bancos.
8. Data Grid: visualização e edição de registros.
9. Data Transfer: importação e exportação.
10. ERD: diagramas.
11. Storage: persistência local.
12. Security: credenciais e criptografia.
13. Settings: configurações.
14. Extensions: sistema de extensibilidade.

Evite acoplamento entre a camada de interface e os drivers de banco de dados.

A interface não deve executar operações pesadas diretamente na thread principal.

Utilize operações assíncronas, canais de comunicação e gerenciamento adequado de estado, respeitando as possibilidades oferecidas pelo GPUI.

---

## 6. Qualidade e experiência do usuário

A aplicação deve:

- Ter aparência de software desktop profissional.
- Ser rápida e responsiva.
- Suportar grandes volumes de dados.
- Evitar travamentos.
- Ter tratamento adequado de erros.
- Apresentar mensagens claras.
- Ter estados de carregamento.
- Possuir feedback visual nas operações.
- Preservar o estado das abas.
- Permitir recuperação de sessões.
- Suportar múltiplas conexões.
- Ter navegação consistente.
- Possuir atalhos de teclado.

Evite criar funcionalidades apenas visuais ou botões sem implementação.

Toda ação exibida na interface deverá possuir comportamento funcional ou estar explicitamente identificada como recurso ainda não implementado.

---

## 7. Estratégia de engenharia reversa

Antes de desenvolver funcionalidades, estude o comportamento do DBeaver Community Edition.

Utilize como referência:

- Interface original.
- Menus.
- Toolbars.
- Context Menus.
- Diálogos.
- Fluxos de conexão.
- SQL Editor.
- Data Grid.
- Database Navigator.
- Configurações.
- Comportamento de cada ferramenta.

Se o código-fonte do DBeaver CE estiver disponível, utilize-o para compreender os contratos funcionais, comportamentos e estruturas de dados, respeitando suas respectivas licenças.

Crie um inventário de funcionalidades e classifique cada uma:

- Implementada.
- Parcialmente implementada.
- Não implementada.
- Não aplicável ao SGBD.

Não considere uma funcionalidade concluída apenas porque existe uma tela correspondente.

A implementação deverá ser validada com testes reais.

---

## 8. Plano de desenvolvimento

Desenvolva em etapas:

**Fase 1 — Fundação**
- Estrutura do projeto.
- Inicialização GPUI.
- Design System.
- Layout principal.
- Gerenciamento de estado.
- Sistema de configurações.

**Fase 2 — Conexões**
- Connection Manager.
- Drivers.
- Testes de conexão.
- Persistência.
- Database Navigator.

**Fase 3 — SQL Editor**
- Editor.
- Syntax Highlighting.
- Autocomplete.
- Execução SQL.
- Histórico.

**Fase 4 — Data Grid**
- Visualização.
- Paginação.
- Edição.
- Filtros.
- Ordenação.
- Persistência de alterações.

**Fase 5 — Estrutura do banco**
- Tabelas.
- Colunas.
- Índices.
- Constraints.
- DDL Editor.

**Fase 6 — Ferramentas avançadas**
- ER Diagram.
- Data Transfer.
- Execution Plans.
- Monitoramento.
- Gerenciamento de usuários.

**Fase 7 — Acabamento**
- Preferências.
- Atalhos.
- Recuperação de sessão.
- Otimização.
- Testes.
- Compatibilidade.

---

## 9. Regras obrigatórias de desenvolvimento

1. Antes de criar qualquer componente, analise a estrutura existente do projeto.
2. Não recrie funcionalidades que já estejam implementadas.
3. Não faça alterações desnecessárias em módulos existentes.
4. Mantenha o código organizado e modular.
5. Utilize os recursos nativos do GPUI.
6. Evite dependências desnecessárias.
7. Adicione comentários em nível de função explicando responsabilidades e comportamentos relevantes.
8. Trate erros adequadamente.
9. Implemente testes para regras importantes.
10. Não utilize dados simulados como substitutos permanentes de funcionalidades reais.
11. Não apresente uma funcionalidade como concluída se ela ainda não estiver operacional.
12. Mantenha um inventário atualizado de funcionalidades.
13. Preserve compatibilidade com os bancos suportados.
14. Documente decisões arquiteturais relevantes.
15. Escreva mensagens de commit em português brasileiro.

## 10. Resultado esperado

Quero construir um cliente de banco de dados desktop de alto nível, com experiência comparável ao DBeaver Community Edition.

O software deverá ser reconhecido como uma ferramenta completa de desenvolvimento e administração de bancos de dados, não apenas como um editor SQL.

Priorize funcionalidade real, arquitetura sólida, desempenho e qualidade visual.

**Importante:** não tente implementar tudo de uma só vez. Trabalhe por etapas, mantenha o inventário de paridade atualizado e entregue funcionalidades completas e testáveis antes de avançar para a próxima etapa.

Comece analisando o projeto atual, identificando o que já existe, propondo a arquitetura e apresentando um plano de implementação priorizado. Não comece reescrevendo ou substituindo código sem antes compreender a estrutura existente.

## 11. Diretrizes arquiteturais adicionais e estratégia de paridade

Estas diretrizes são obrigatórias para orientar a arquitetura e evitar problemas de escalabilidade durante o desenvolvimento.

### 11.1. Separação entre GPUI e Core

A interface GPUI deve ser responsável exclusivamente pela apresentação, interação e gerenciamento do estado visual.

Toda a lógica de negócio deverá permanecer em módulos Rust independentes da interface.

Separar rigorosamente:

- GPUI: componentes, telas, eventos, navegação e estado visual.
- Core: regras de negócio e orquestração.
- Database Engine: execução de consultas e operações de banco.
- Drivers: comunicação específica com cada SGBD.
- Metadata Engine: descoberta e interpretação dos metadados.
- SQL Engine: parsing, formatação, autocomplete e análise SQL.
- Data Engine: paginação, edição, filtros e transferência de dados.

O Core não poderá depender de GPUI.

As operações de banco deverão ser executadas fora da thread principal da interface, utilizando mecanismos assíncronos e comunicação apropriada com a camada visual.

Essa separação deve permitir futuramente utilizar o mesmo Core em outras interfaces, ferramentas de linha de comando ou serviços, sem reescrever a lógica de negócio.

### 11.2. Arquitetura extensível de drivers

Não implementar uma camada universal que obrigue todos os bancos a se comportarem da mesma maneira.

Criar um contrato comum de driver, denominado `DatabaseDriver`, com funcionalidades compartilhadas e extensões específicas por SGBD.

Cada driver deverá controlar suas particularidades:

- Sintaxe SQL.
- Tipos de dados.
- Metadados.
- Transações.
- Paginação.
- Procedures e Functions.
- Gerenciamento de usuários.
- Índices e constraints.
- Execution Plans.
- Recursos exclusivos do banco.

A arquitetura deverá permitir adicionar novos drivers sem modificar o funcionamento dos módulos centrais.

Criar um sistema de capabilities para identificar dinamicamente quais funcionalidades cada driver suporta.

Exemplo conceitual:

```rust
pub struct DatabaseCapabilities {
    pub supports_transactions: bool,
    pub supports_schemas: bool,
    pub supports_procedures: bool,
    pub supports_functions: bool,
    pub supports_materialized_views: bool,
    pub supports_explain_plan: bool,
    pub supports_ssh_tunnel: bool,
}
```

A interface deverá adaptar menus, ferramentas e operações de acordo com as capabilities do driver selecionado.

### 11.3. PostgreSQL como primeiro banco de referência

O PostgreSQL será o primeiro SGBD implementado integralmente.

Utilizá-lo como referência para validar:

- Arquitetura de drivers.
- Gerenciamento de conexões.
- Introspecção de metadados.
- Database Navigator.
- SQL Editor.
- Autocomplete.
- Data Grid.
- Edição de registros.
- Transações.
- DDL.
- Execution Plans.
- Importação e exportação.

Somente depois de consolidar a arquitetura com PostgreSQL, avançar para outros SGBDs.

O Firebird deverá ser considerado um dos próximos drivers importantes, respeitando suas particularidades de sintaxe, metadados e conexão.

### 11.4. Data Grid com virtualização

O Data Grid deve ser desenvolvido considerando grandes volumes de dados desde o início.

Não carregar todos os registros de uma tabela na memória.

Implementar:

- Virtualização de linhas.
- Virtualização de colunas quando necessário.
- Paginação no banco.
- Carregamento incremental.
- Controle de memória.
- Cache de registros.
- Ordenação e filtros executados preferencialmente no banco.
- Edição com controle de alterações pendentes.
- Gerenciamento eficiente de seleção.
- Suporte a diferentes tipos de dados.

O componente deverá permanecer responsivo mesmo trabalhando com tabelas que possuem milhões de registros.

Não confundir virtualização visual com carregamento integral dos dados. Ambas as estratégias deverão ser consideradas.

### 11.5. Matriz de paridade com DBeaver CE

Manter um documento chamado `FEATURE_PARITY.md`.

Esse documento deverá listar as funcionalidades identificadas no DBeaver Community Edition e acompanhar o progresso da implementação.

Cada funcionalidade deverá possuir:

- Nome.
- Categoria.
- Descrição.
- Prioridade.
- SGBDs compatíveis.
- Status de implementação.
- Referência de comportamento no DBeaver.
- Testes realizados.
- Observações e limitações.

Utilizar os seguintes estados:

- `NOT_STARTED`: não iniciada.
- `IN_PROGRESS`: em desenvolvimento.
- `PARTIAL`: parcialmente implementada.
- `IMPLEMENTED`: implementada.
- `TESTED`: implementada e validada.
- `NOT_APPLICABLE`: não aplicável ao contexto.

Uma funcionalidade somente poderá ser considerada `TESTED` quando tiver sido validada com operações reais e testes apropriados.

### 11.6. Critérios de conclusão de módulos

Cada módulo deverá ser considerado concluído somente quando:

1. Possuir interface funcional.
2. Possuir integração real com o Core.
3. Executar operações reais no banco quando aplicável.
4. Possuir tratamento de erros.
5. Possuir estados de carregamento e feedback.
6. Possuir testes adequados.
7. Respeitar as capabilities dos drivers.
8. Estar documentado no `FEATURE_PARITY.md`.

Não criar botões, menus ou telas meramente ilustrativas como substitutos de funcionalidades.

### 11.7. Organização do desenvolvimento

Antes de implementar qualquer módulo:

1. Analisar a arquitetura existente.
2. Identificar dependências.
3. Verificar componentes reutilizáveis.
4. Consultar o `FEATURE_PARITY.md`.
5. Definir a implementação e os critérios de aceitação.
6. Desenvolver a funcionalidade.
7. Executar testes.
8. Atualizar a documentação e a matriz de paridade.

Não avançar criando várias funcionalidades incompletas simultaneamente.

Priorizar módulos completos, testáveis e integrados entre si.

### 11.8. Princípio arquitetural fundamental

O projeto deverá seguir este princípio:

**GPUI apresenta. Core coordena. Database Engine executa. Drivers conhecem os bancos.**

Nenhuma regra de negócio importante deverá ficar acoplada aos componentes visuais.

Essa decisão é fundamental para garantir manutenção, extensibilidade, desempenho e evolução do projeto a longo prazo.
