//! 李语言抽象语法树，采用 arena 与索引组织节点

/// AST 节点索引
pub type NodeId = usize;

/// 抽象语法树，所有节点集中存放于 nodes
pub struct Ast {
    pub nodes: Vec<Node>,
}

/// AST 节点种类
pub enum Node {
    /// 函数声明：名称、返回类型、函数体
    FnDecl {
        name: NodeId,
        ret: NodeId,
        body: NodeId,
    },
    /// 语句块
    Block(Vec<NodeId>),
    /// 返回语句
    Return(NodeId),
    /// 整数字面量
    IntLit(i64),
}

/// 创建空语法树
pub fn new_ast() -> Ast {
    todo!()
}
